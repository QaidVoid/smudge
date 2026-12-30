//! The widget that shows a terminal and takes its input.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::clipboard;
use smudge_core::element::{Element, Value, for_each};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{
    ButtonEvent, ClipboardAction, Handled, Key, KeyEvent, Modifiers, PointerButton, PointerKind,
};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::{
    Role, Semantics, TEXT_RUN_CAP, TextAffinity, TextOffset, TextRun, TextSelection,
};
use smudge_core::style::{ComputedText, Edges, Length, Part, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorToken, ColorValue};
use smudge_core::timer::{self, TimerHandle, after, every, every_after};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::widget_text::WidgetText;
use smudge_core::window::{self, Cursor};
use smudge_text::TextSystem;
use unicode_width::UnicodeWidthChar;
use web_time::Instant;

use super::cell::{Cell as TextCell, Flags, Ink, Row, Underline};
use super::draw::{CursorLook, Look, Palette, Shapes};
use super::emulator::Shape;
use super::grid::Place;
use super::input::{self, MouseAct};
use super::io::{CountHandler, State, TerminalIo};
use super::select::{Found, Selection, Unit, span_columns};
use crate::containers::measured;

/// How long the cursor shows or hides in one blink.
const BLINK: Duration = Duration::from_millis(530);

/// How soon a press has to follow another one to count with it.
const MULTI_PRESS: Duration = Duration::from_millis(500);

/// How often a selection that is held past an edge scrolls on.
const SCROLL_ON: Duration = Duration::from_millis(50);

/// The most rows that lie between the first one that shows and the one that
/// positions are counted from, so that all positions stay exact.
const FAR: u64 = 1024;

/// The least length of the thumb of the scrollbar, in logical pixels.
const LEAST_THUMB: f32 = 24.0;

/// One of the elements that show a row. Rows that scroll keep theirs.
#[derive(Clone)]
struct Slot {
    look: Rc<RefCell<Look>>,
    /// Changes when the row has to be drawn again.
    changed: RwSignal<u64>,
    top: RwSignal<f32>,
}

/// What the scrollbar shows, in rows.
#[derive(Clone, Copy, Default, PartialEq)]
struct Bar {
    above: u64,
    shown: u64,
    all: u64,
}

impl Bar {
    /// Returns where the thumb starts and how long it is on a track.
    fn thumb(self, track: f32) -> (f32, f32) {
        let share = self.shown as f32 / self.all.max(1) as f32;
        let length = (track * share).max(LEAST_THUMB).min(track);
        let hidden = (self.all - self.shown).max(1) as f32;
        ((track - length) * self.above as f32 / hidden, length)
    }
}

/// What a held button does.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// Nothing, or something that another handler does.
    None,
    Select,
    /// The program hears of it.
    Program(u8),
}

type TextHandler = Rc<dyn Fn(&str)>;

#[derive(Default)]
struct Handlers {
    title: Option<TextHandler>,
    link: Option<TextHandler>,
    bell: Option<Rc<dyn Fn()>>,
}

struct View {
    /// Keeps the signals alive, also those that a run of an effect creates.
    owner: Owner,
    io: TerminalIo,
    handlers: RefCell<Handlers>,
    shapes: RefCell<Shapes>,
    palette: Cell<Palette>,
    /// The text style and the scale that `shapes` was made for.
    text: RwSignal<Option<ComputedText>>,
    /// The content box of the terminal in paint coordinates, and what to add to
    /// a position in the terminal to get one in that box.
    content: RwSignal<Rect>,
    inset: Cell<Point>,
    slots: RefCell<Vec<Slot>>,
    rows: RwSignal<usize>,
    /// The size of a row, in logical pixels.
    row_size: RwSignal<(f32, f32)>,
    /// The number of the row at the top of the content that scrolls.
    base: Cell<u64>,
    offset: RwSignal<f32>,
    bar: RwSignal<Bar>,
    focused: RwSignal<bool>,
    /// Whether the program knows that the terminal has the focus.
    told_focus: Cell<bool>,
    lit: RwSignal<bool>,
    blink: RefCell<Option<TimerHandle>>,
    /// The cursor when the blink last started over.
    blink_at: Cell<Option<Place>>,
    composed: RefCell<Option<String>>,
    /// The cell under the mouse.
    under: Cell<Option<Place>>,
    link: RefCell<Option<Found>>,
    on_link: RwSignal<bool>,
    held: Cell<Held>,
    /// The time and the place of the last press, and how many came together.
    pressed: Cell<Option<(Instant, Place, u8)>>,
    /// Where a held pointer is, while it selects.
    dragged: Cell<Point>,
    scrolls_on: RefCell<Option<TimerHandle>>,
    /// The parts of a wheel step and of a drag that make no whole row.
    wheel: Cell<f32>,
    pan: Cell<f32>,
}

/// The widget behind [`terminal`].
pub struct TerminalView(Rc<View>);

impl View {
    fn new(io: TerminalIo) -> View {
        let owner = Owner::root();
        let kept = owner.clone();
        owner.with(|| View {
            owner: kept,
            io,
            handlers: RefCell::default(),
            shapes: RefCell::default(),
            palette: Cell::default(),
            text: RwSignal::new(None),
            content: RwSignal::new(Rect::default()),
            inset: Cell::default(),
            slots: RefCell::default(),
            rows: RwSignal::new(0),
            row_size: RwSignal::new((0.0, 0.0)),
            base: Cell::new(0),
            offset: RwSignal::new(0.0),
            bar: RwSignal::new(Bar::default()),
            focused: RwSignal::new(false),
            told_focus: Cell::new(false),
            lit: RwSignal::new(true),
            blink: RefCell::new(None),
            blink_at: Cell::new(None),
            composed: RefCell::new(None),
            under: Cell::new(None),
            link: RefCell::new(None),
            on_link: RwSignal::new(false),
            held: Cell::new(Held::None),
            pressed: Cell::new(None),
            dragged: Cell::default(),
            scrolls_on: RefCell::new(None),
            wheel: Cell::new(0.0),
            pan: Cell::new(0.0),
        })
    }

    /// Reads new output and brings the rows up to date. It runs again whenever
    /// something changes that it reads here.
    fn refresh(&self) {
        let shared = &self.io.0;
        shared.arrived.with(|_| ());
        shared.shown.with(|_| ());
        if !self.fit() {
            return;
        }
        if self.io.read() {
            let io = self.io.clone();
            after(Duration::ZERO, move || io.wake());
        }
        self.tell();
        self.tell_focus();
        self.place();
    }

    /// Gives the terminal the size of its box, and returns whether it has one.
    fn fit(&self) -> bool {
        let scale = window::scale();
        let fonts = TextSystem::font_generation();
        let metrics = self.text.with(|text| {
            let text = text.as_ref()?;
            let mut shapes = self.shapes.borrow_mut();
            if shapes.follow(text, scale, fonts) {
                for slot in &*self.slots.borrow() {
                    slot.look.borrow_mut().row = u64::MAX;
                }
            }
            Some(shapes.metrics())
        });
        let Some(metrics) = metrics else {
            return false;
        };
        let content = self.content.get();
        if content.is_empty() {
            return false;
        }
        let count = |length: f32, of: f32| ((length + 0.01) / of) as usize;
        let columns = count(content.width(), metrics.width);
        let rows = count(content.height(), metrics.height);
        let (columns, rows) = {
            let state = &mut *self.io.0.state.borrow_mut();
            state.resize(columns, rows);
            let grid = state.emulator.grid();
            (grid.columns(), grid.rows())
        };
        self.rows.set_if_new(rows);
        let size = (columns as f32 * metrics.width, metrics.height);
        self.row_size.set_if_new(size);
        self.io.0.grid.set_if_new((columns as u16, rows as u16));
        true
    }

    /// Tells the app what the program said to it.
    fn tell(&self) {
        let (title, bell) = {
            let emulator = &mut self.io.0.state.borrow_mut().emulator;
            (emulator.title.take(), std::mem::take(&mut emulator.bell))
        };
        if let Some(title) = title {
            let handler = self.handlers.borrow().title.clone();
            if let Some(handler) = handler {
                handler(&title);
            }
        }
        if bell {
            let handler = self.handlers.borrow().bell.clone();
            if let Some(handler) = handler {
                handler();
            }
        }
    }

    fn tell_focus(&self) {
        let focused = self.focused.get() && window::focused();
        if self.told_focus.replace(focused) == focused {
            return;
        }
        if self.io.0.state.borrow().emulator.modes.focus {
            self.io.send(if focused { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    fn slot(&self, at: usize) -> Slot {
        let mut slots = self.slots.borrow_mut();
        while slots.len() <= at {
            slots.push(Slot {
                look: Rc::new(RefCell::new(Look {
                    row: u64::MAX,
                    ..Look::default()
                })),
                changed: self.owner.with(|| RwSignal::new(0)),
                top: self.owner.with(|| RwSignal::new(0.0)),
            });
        }
        slots[at].clone()
    }

    /// Finds out what each row shows, and marks those that changed.
    fn place(&self) {
        let focused = self.focused.get() && window::focused();
        let lit = self.lit.get();
        let still = window::reduced_motion();
        let state = &mut *self.io.0.state.borrow_mut();
        let top = state.shown_top();
        let modes = state.emulator.modes;
        let grid = state.emulator.grid();
        let (columns, rows) = (grid.columns(), grid.rows());
        let numbers = grid.numbers();
        let link = self.under.get().and_then(|at| {
            grid.link_at(Place {
                row: at.row + top,
                ..at
            })
        });
        let cursor = grid.cursor_place();
        self.run_blink(modes.visible && modes.blinks && focused && !still, cursor);
        let caret = state.caret;
        let shows = caret.is_some() || modes.visible && (lit || !focused);
        let cursor = caret.unwrap_or(cursor);
        let height = self.row_size.read(|size| size.1);
        let base = self.base.get();
        if top < base || top - base > FAR {
            self.base.set(top);
        }
        let base = self.base.get();
        for row in 0..rows as u64 {
            let number = top + row;
            let slot = self.slot((number % rows as u64) as usize);
            let here = number == cursor.row;
            let look = Look {
                row: number,
                selected: state
                    .selection
                    .map_or(0..0, |selection| selection.columns(number, columns)),
                link: link.as_ref().map_or(0..0, |link| {
                    span_columns(link.from, link.to, number, columns)
                }),
                cursor: (here && shows).then_some(CursorLook {
                    column: cursor.column,
                    shape: if caret.is_some() {
                        Shape::Block
                    } else {
                        modes.shape
                    },
                    focused,
                }),
                composed: if here {
                    self.composed.borrow().clone()
                } else {
                    None
                },
            };
            let changed = state.emulator.grid_mut().drawn(number);
            if changed || *slot.look.borrow() != look {
                *slot.look.borrow_mut() = look;
                slot.changed.update(|count| *count = count.wrapping_add(1));
            }
            slot.top.set_if_new((number - base) as f32 * height);
        }
        self.offset.set_if_new((top - base) as f32 * height);
        self.bar.set_if_new(Bar {
            above: top - numbers.start,
            shown: rows as u64,
            all: numbers.end - numbers.start,
        });
        self.on_link.set_if_new(link.is_some());
        *self.link.borrow_mut() = link;
    }

    /// Lets the cursor blink, from the start whenever it moved.
    fn run_blink(&self, blinks: bool, cursor: Place) {
        if !blinks {
            *self.blink.borrow_mut() = None;
            self.lit.set_if_new(true);
        } else if self.blink_at.get() != Some(cursor) || self.blink.borrow().is_none() {
            self.lit.set_if_new(true);
            let lit = self.lit.clone();
            let timer = every_after(BLINK, BLINK, move || lit.update(|lit| *lit = !*lit));
            *self.blink.borrow_mut() = Some(timer);
        }
        self.blink_at.set(Some(cursor));
    }

    /// Returns the cell at a position in the terminal, as a row of the view and
    /// a column. `side` is what to add to find an edge between two cells.
    fn cell_at(&self, at: Point, side: f32) -> Place {
        let inset = self.inset.get();
        let metrics = self.shapes.borrow().metrics();
        let state = self.io.0.state.borrow();
        let grid = state.emulator.grid();
        let column = ((at.x - inset.x) / metrics.width.max(1.0) + side).max(0.0) as usize;
        let row = ((at.y - inset.y) / metrics.height.max(1.0)).max(0.0) as usize;
        Place {
            row: row.min(grid.rows() - 1) as u64,
            column: column.min(grid.columns() - usize::from(side == 0.0)),
        }
    }

    /// Returns the place in the text that a position means to a selection.
    fn place_at(&self, at: Point, unit: Unit) -> Place {
        let side = if unit == Unit::Cell { 0.5 } else { 0.0 };
        let place = self.cell_at(at, side);
        Place {
            row: place.row + self.io.0.state.borrow().shown_top(),
            ..place
        }
    }

    fn select(&self, at: Point, unit: Unit) {
        let place = self.place_at(at, unit);
        let state = &mut *self.io.0.state.borrow_mut();
        state.caret = None;
        state.selection = Some(Selection::new(state.emulator.grid(), place, unit));
    }

    fn extend(&self, at: Point) {
        let Some(unit) = self.io.0.state.borrow().selection.map(|s| s.unit) else {
            return;
        };
        let place = self.place_at(at, unit);
        let state = &mut *self.io.0.state.borrow_mut();
        if let Some(selection) = &mut state.selection {
            selection.extend(state.emulator.grid(), place);
        }
    }

    /// Extends the selection to a held pointer, and scrolls on while it is above
    /// or below the terminal.
    fn drag(self: &Rc<Self>, at: Point) {
        self.dragged.set(at);
        self.extend(at);
        self.io.show();
        let outside = self.outside() != 0;
        if !outside {
            *self.scrolls_on.borrow_mut() = None;
        } else if self.scrolls_on.borrow().is_none() {
            let view = Rc::downgrade(self);
            let timer = every(SCROLL_ON, move || {
                if let Some(view) = view.upgrade() {
                    let rows = view.outside();
                    view.io.0.state.borrow_mut().scroll(rows);
                    view.extend(view.dragged.get());
                    view.io.show();
                }
            });
            *self.scrolls_on.borrow_mut() = Some(timer);
        }
    }

    /// Returns how many rows a held pointer is above or below the terminal.
    fn outside(&self) -> i64 {
        let y = self.dragged.get().y - self.inset.get().y;
        let height = self.shapes.borrow().metrics().height.max(1.0);
        let rows = self.rows.read(|rows| *rows) as f32;
        if y < 0.0 {
            ((y / height).floor() as i64).max(-8)
        } else if y > rows * height {
            ((y / height - rows).ceil() as i64).min(8)
        } else {
            0
        }
    }

    fn release(&self) {
        *self.scrolls_on.borrow_mut() = None;
        self.held.set(Held::None);
        let mut state = self.io.0.state.borrow_mut();
        if state
            .selection
            .is_some_and(|selection| selection.is_empty())
        {
            state.selection = None;
        }
    }

    /// Offers the selected text to a middle press, on systems that have that.
    fn offer(&self) {
        if let Some(text) = self.io.selected_text() {
            clipboard::with(|clipboard| {
                if let Some(selection) = clipboard.selection() {
                    selection.set(text);
                }
            });
        }
    }

    fn report(&self, act: MouseAct, button: Option<u8>, held: Modifiers, at: Point) {
        let cell = self.cell_at(at, 0.0);
        let bytes = {
            let state = self.io.0.state.borrow();
            let place = (cell.column, cell.row as usize);
            input::mouse(&state.emulator.modes, act, button, held, place)
        };
        if !bytes.is_empty() {
            self.io.send(&bytes);
        }
    }

    fn button_down(&self, event: ButtonEvent) -> Handled {
        if event.pointer.kind == PointerKind::Touch {
            return Handled::No;
        }
        let button = match event.button {
            PointerButton::Primary => 0,
            PointerButton::Middle => 1,
            PointerButton::Secondary => 2,
            _ => return Handled::No,
        };
        let held = event.modifiers;
        if self.io.0.state.borrow().takes_mouse() && !held.shift {
            self.held.set(Held::Program(button));
            self.report(MouseAct::Press, Some(button), held, event.position);
            return Handled::Yes;
        }
        match event.button {
            PointerButton::Middle => {
                let io = self.io.clone();
                clipboard::read_selection(move |text| {
                    if let Some(text) = text {
                        io.paste(&text);
                    }
                });
                Handled::Yes
            }
            PointerButton::Primary => {
                if held.command() && self.open(event.position) {
                    return Handled::Yes;
                }
                self.press(event);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn press(&self, event: ButtonEvent) {
        let at = event.position;
        self.held.set(Held::Select);
        self.dragged.set(at);
        let cell = self.cell_at(at, 0.0);
        let now = timer::now();
        let count = match self.pressed.get() {
            Some((then, there, count))
                if there == cell && now.saturating_duration_since(then) < MULTI_PRESS =>
            {
                count % 3 + 1
            }
            _ => 1,
        };
        self.pressed.set(Some((now, cell, count)));
        let extends = event.modifiers.shift && self.io.0.state.borrow().selection.is_some();
        match count {
            1 if extends => self.extend(at),
            1 => self.select(at, Unit::Cell),
            2 => self.select(at, Unit::Word),
            _ => self.select(at, Unit::Line),
        }
        self.io.show();
    }

    /// Passes the address at a position to the app, if there is one.
    fn open(&self, at: Point) -> bool {
        let place = self.place_at(at, Unit::Word);
        let found = self.io.0.state.borrow().emulator.grid().link_at(place);
        let handler = self.handlers.borrow().link.clone();
        let (Some(found), Some(handler)) = (found, handler) else {
            return false;
        };
        handler(&found.address);
        true
    }

    fn wheel(&self, delta: Point) -> Handled {
        let height = self.shapes.borrow().metrics().height;
        if delta.y == 0.0 || !delta.y.is_finite() || height <= 0.0 {
            return Handled::No;
        }
        let whole = self.wheel.get() + delta.y / height;
        let rows = whole.trunc();
        self.wheel.set(whole - rows);
        let rows = rows as i64;
        let (takes_mouse, keys, modes) = {
            let state = self.io.0.state.borrow();
            let modes = state.emulator.modes;
            let keys = state.emulator.in_other && modes.wheel_keys;
            (state.takes_mouse(), keys, modes)
        };
        let times = rows.unsigned_abs().min(64);
        if takes_mouse {
            let button = if rows < 0 { 64 } else { 65 };
            let cell = self.under.get().unwrap_or_default();
            let place = (cell.column, cell.row as usize);
            let held = Modifiers::default();
            let bytes = input::mouse(&modes, MouseAct::Press, Some(button), held, place);
            self.io.send(&bytes.repeat(times as usize));
            return Handled::Yes;
        }
        if keys {
            let mut bytes = String::new();
            let key = if rows < 0 {
                Key::ArrowUp
            } else {
                Key::ArrowDown
            };
            input::key(&press(key), &modes, &mut bytes);
            self.io.send(bytes.repeat(times as usize).as_bytes());
            return Handled::Yes;
        }
        let mut state = self.io.0.state.borrow_mut();
        let before = state.shown_top();
        let grid = state.emulator.grid();
        let can = if delta.y < 0.0 {
            before > grid.numbers().start
        } else {
            before < grid.top()
        };
        state.scroll(rows);
        drop(state);
        self.io.show();
        if can { Handled::Yes } else { Handled::No }
    }

    fn key(&self, event: &KeyEvent) -> Handled {
        let focused = self.focused.read(|focused| *focused);
        if !event.pressed || !focused || self.composed.borrow().is_some() {
            return Handled::No;
        }
        let held = event.modifiers;
        let mac = cfg!(target_os = "macos");
        let shortcut = if mac {
            held.meta && !held.control
        } else {
            held.control && held.shift && !held.alt
        };
        if held.control && held.shift && event.key == Key::Space {
            self.toggle_caret();
            return Handled::Yes;
        }
        if shortcut {
            if let Some(action) = ClipboardAction::from_key(event) {
                return self.clipboard(action);
            }
            if matches!(&event.key, Key::Character(key) if key.eq_ignore_ascii_case("a")) {
                self.select_all();
                return Handled::Yes;
            }
        }
        if held.meta || event.key == Key::Tab && held.control {
            return Handled::No;
        }
        if self.io.0.state.borrow().caret.is_some() {
            return self.caret_key(event);
        }
        if held.shift && !held.control && !held.alt && self.scroll_key(&event.key) {
            return Handled::Yes;
        }
        let mut bytes = String::new();
        let modes = self.io.0.state.borrow().emulator.modes;
        input::key(event, &modes, &mut bytes);
        if bytes.is_empty() {
            return Handled::No;
        }
        self.type_text(bytes.as_bytes());
        Handled::Yes
    }

    /// Sends what the user typed, and shows the end of the output.
    fn type_text(&self, bytes: &[u8]) {
        self.io.send(bytes);
        let changed = {
            let state = &mut *self.io.0.state.borrow_mut();
            state.selection.take().is_some() | state.top.take().is_some()
        };
        if changed {
            self.io.show();
        }
    }

    fn scroll_key(&self, key: &Key) -> bool {
        let mut state = self.io.0.state.borrow_mut();
        if state.emulator.in_other {
            return false;
        }
        let page = state.emulator.grid().rows() as i64;
        let rows = match key {
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::Home => i64::MIN,
            Key::End => i64::MAX,
            _ => return false,
        };
        state.scroll(rows);
        drop(state);
        self.io.show();
        true
    }

    fn clipboard(&self, action: ClipboardAction) -> Handled {
        match action {
            ClipboardAction::Copy => {
                let Some(text) = self.io.selected_text() else {
                    return Handled::No;
                };
                clipboard::with(|clipboard| clipboard.try_set(text));
            }
            ClipboardAction::Cut => return Handled::No,
            ClipboardAction::Paste => {
                let io = self.io.clone();
                clipboard::read(move |text| {
                    if let Some(text) = text {
                        io.paste(&text);
                    }
                });
            }
        }
        Handled::Yes
    }

    fn select_all(&self) {
        {
            let state = &mut *self.io.0.state.borrow_mut();
            let grid = state.emulator.grid();
            let numbers = grid.numbers();
            let last = numbers.clone().rev();
            let mut last = last.filter(|row| grid.line(*row).is_some_and(|line| line.len() > 0));
            let from = Place {
                row: numbers.start,
                column: 0,
            };
            let to = Place {
                row: last.next().unwrap_or(numbers.start),
                column: grid.columns(),
            };
            state.selection = Some(Selection {
                anchor: (from, from),
                unit: Unit::Cell,
                from,
                to,
            });
        }
        self.io.show();
    }

    /// Starts to select with the keyboard, or ends that.
    fn toggle_caret(&self) {
        {
            let state = &mut *self.io.0.state.borrow_mut();
            state.caret = match state.caret {
                Some(_) => None,
                None => {
                    let cursor = state.emulator.grid().cursor_place();
                    let top = state.shown_top();
                    let rows = state.emulator.grid().rows() as u64;
                    Some(Place {
                        row: cursor.row.clamp(top, top + rows - 1),
                        ..cursor
                    })
                }
            };
        }
        self.io.show();
    }

    /// Moves the place where the keyboard selects.
    fn caret_key(&self, event: &KeyEvent) -> Handled {
        let held = event.modifiers;
        if event.key == Key::Enter {
            self.clipboard(ClipboardAction::Copy);
        }
        let state = &mut *self.io.0.state.borrow_mut();
        let Some(caret) = state.caret else {
            return Handled::No;
        };
        let grid = state.emulator.grid();
        let numbers = grid.numbers();
        let (columns, rows) = (grid.columns(), grid.rows() as u64);
        let mut to = caret;
        match event.key {
            Key::Enter | Key::Escape => {
                state.caret = None;
                state.selection = None;
                self.io.show();
                return Handled::Yes;
            }
            Key::ArrowLeft if to.column > 0 => to.column -= 1,
            Key::ArrowLeft if to.row > numbers.start => {
                to.row -= 1;
                to.column = columns - 1;
            }
            Key::ArrowRight if to.column + 1 < columns => to.column += 1,
            Key::ArrowRight if to.row + 1 < numbers.end => {
                to.row += 1;
                to.column = 0;
            }
            Key::ArrowUp => to.row = to.row.saturating_sub(1),
            Key::ArrowDown => to.row += 1,
            Key::PageUp => to.row = to.row.saturating_sub(rows),
            Key::PageDown => to.row += rows,
            Key::Home => to.column = 0,
            Key::End => {
                let len = grid.line(to.row).map_or(0, Row::len);
                to.column = len.min(columns - 1);
            }
            _ => return Handled::Yes,
        }
        to.row = to.row.clamp(numbers.start, numbers.end - 1);
        if held.shift {
            let mut selection = state
                .selection
                .unwrap_or_else(|| Selection::new(grid, caret, Unit::Cell));
            selection.extend(grid, to);
            state.selection = Some(selection);
        } else {
            state.selection = None;
        }
        state.caret = Some(to);
        let top = state.shown_top();
        if to.row < top {
            state.scroll(-((top - to.row) as i64));
        } else if to.row >= top + rows {
            state.scroll((to.row + 1 - top - rows) as i64);
        }
        self.io.show();
        Handled::Yes
    }

    /// Follows the mouse to the cell under it.
    fn hover(&self, at: Option<Point>) {
        let cell = at.map(|at| self.cell_at(at, 0.0));
        if self.under.replace(cell) == cell {
            return;
        }
        if let (Some(at), true) = (at, self.held.get() == Held::None) {
            self.report(MouseAct::Move, None, Modifiers::default(), at);
        }
        self.io.show();
    }

    /// Returns the links that show, from the top.
    fn links(&self, state: &State) -> Vec<Found> {
        let grid = state.emulator.grid();
        let top = state.shown_top();
        grid.links(top..top + grid.rows() as u64)
    }

    /// Describes the rows that show to assistive technology.
    fn describe(&self) -> Semantics {
        let state = self.io.0.state.borrow();
        let grid = state.emulator.grid();
        let metrics = self.shapes.borrow().metrics();
        let origin = self.inset.get();
        let top = state.shown_top();
        let rows = grid.rows();
        let cursor = state.caret.unwrap_or(grid.cursor_place());
        let selection = state.selection.filter(|selection| !selection.is_empty());
        let (anchor, focus) = selection.map_or((cursor, cursor), |selection| {
            let focus = selection.focus();
            let anchor = if focus == selection.from {
                selection.to
            } else {
                selection.from
            };
            (anchor, focus)
        });
        let links = self.links(&state);
        let mut ends: Vec<(Place, usize)> = [anchor, focus]
            .into_iter()
            .chain(links.iter().flat_map(|link| [link.from, link.to]))
            .map(|place| (place, 0))
            .collect();
        let mut runs = Vec::new();
        let mut start = 0;
        for row in 0..rows {
            let number = top + row as u64;
            let Some(line) = grid.line(number) else {
                break;
            };
            let y = origin.y + row as f32 * metrics.height;
            let mut run = Run {
                start,
                continues: row > 0 && grid.line(number - 1).is_some_and(|line| line.wrapped),
                ..Run::default()
            };
            let mut len = line.len();
            if cursor.row == number {
                len = len.max(cursor.column);
            }
            let mut column = 0;
            while column < len {
                if run.lengths.len() + 1 == TEXT_RUN_CAP {
                    let next = Run {
                        start: run.start + run.text.len(),
                        continues: true,
                        ..Run::default()
                    };
                    runs.push(std::mem::replace(&mut run, next).finish(
                        origin.x,
                        y,
                        metrics.height,
                    ));
                }
                let wide = line.cells[column].flags.has(Flags::WIDE);
                let cells = 1 + usize::from(wide);
                for (place, byte) in &mut ends {
                    if place.row == number && (column..column + cells).contains(&place.column) {
                        *byte = run.start + run.text.len();
                    }
                }
                let before = run.text.len();
                grid.read(number, column..column + 1, &mut run.text);
                if run.text.len() > before {
                    run.push(
                        before,
                        column as f32 * metrics.width,
                        cells as f32 * metrics.width,
                    );
                }
                column += cells;
            }
            let end = run.start + run.text.len();
            for (place, byte) in &mut ends {
                if place.row == number && place.column >= column || place.row > number {
                    *byte = end;
                }
            }
            if row + 1 < rows && !line.wrapped {
                let before = run.text.len();
                run.text.push('\n');
                run.push(before, column as f32 * metrics.width, 0.0);
            }
            start = run.start + run.text.len();
            runs.push(run.finish(origin.x, y, metrics.height));
        }
        let offset = |byte: usize| TextOffset {
            byte,
            affinity: TextAffinity::default(),
        };
        Semantics {
            value: Some(runs.iter().map(|run| run.text.as_str()).collect()),
            text_selection: Some(TextSelection {
                anchor: offset(ends[0].1),
                focus: offset(ends[1].1),
            }),
            links: ends[2..]
                .as_chunks()
                .0
                .iter()
                .map(|[from, to]| from.1..to.1)
                .collect(),
            text_runs: runs,
            ..Semantics::new(Role::MultilineTextInput)
        }
    }

    fn ime_area(&self) -> Option<Rect> {
        let state = self.io.0.state.borrow();
        let metrics = self.shapes.borrow().metrics();
        let content = self.content.read(|content| *content);
        let at = state.emulator.grid().cursor_place();
        let row = at.row.checked_sub(state.shown_top())?;
        let row = row.min(state.emulator.grid().rows() as u64);
        let x = content.x0 + at.column as f32 * metrics.width;
        let y = content.y0 + row as f32 * metrics.height;
        Some(Rect::new(x, y, x + metrics.width, y + metrics.height))
    }
}

/// A row of text for assistive technology while it grows.
#[derive(Default)]
struct Run {
    start: usize,
    text: String,
    lengths: Vec<u8>,
    positions: Vec<f32>,
    widths: Vec<f32>,
    words: Vec<u8>,
    in_word: bool,
    continues: bool,
}

impl Run {
    /// Adds what was appended to the text after `before` as one character.
    fn push(&mut self, before: usize, x: f32, width: f32) {
        let text = &self.text[before..];
        let in_word = !text.starts_with(char::is_whitespace);
        if in_word && !self.in_word {
            self.words.push(self.lengths.len() as u8);
        }
        self.in_word = in_word;
        self.lengths.push(text.len() as u8);
        self.positions.push(x);
        self.widths.push(width);
    }

    fn finish(mut self, x: f32, y: f32, height: f32) -> TextRun {
        let left = self.positions.first().copied().unwrap_or(0.0);
        let last = self.positions.last().zip(self.widths.last());
        let right = last.map_or(left, |(position, width)| position + width);
        for position in &mut self.positions {
            *position -= left;
        }
        TextRun {
            start: self.start,
            text: self.text,
            character_lengths: self.lengths,
            word_starts: self.words,
            character_positions: self.positions,
            character_widths: self.widths,
            bounds: Rect::new(x + left, y, x + right, y + height),
            right_to_left: false,
            continues_line: self.continues,
        }
    }
}

fn press(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    }
}

/// Writes a signal only when its value changes.
trait SetIfNew<T> {
    fn set_if_new(&self, value: T);
}

impl<T: PartialEq + 'static> SetIfNew<T> for RwSignal<T> {
    fn set_if_new(&self, value: T) {
        if self.read(|now| *now != value) {
            self.set(value);
        }
    }
}

impl Widget for TerminalView {
    fn laid_out(&mut self, rect: Rect, content: Rect) {
        self.0.inset.set(Point {
            x: content.x0 - rect.x0,
            y: content.y0 - rect.y0,
        });
        self.0.content.set_if_new(content);
    }

    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        let same =
            |now: &Option<ComputedText>| now.as_ref().is_some_and(|now| now.same_metrics(text));
        if !self.0.text.read(same) {
            self.0.text.set(Some(text.clone()));
        }
        Dirty::Paint
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
        let selection = cx.part(Part::Selection).paint.background;
        let selection = selection.map(|color| color.resolve(cx.theme));
        let palette = Palette::new(
            cx.theme,
            selection.unwrap_or(smudge_core::geometry::Color::TRANSPARENT),
        );
        self.0.palette.set(palette);
        self.0.io.0.state.borrow_mut().emulator.colors = palette.colors();
    }

    fn ime_area(&self) -> Option<Rect> {
        self.0.ime_area()
    }

    fn composing(&self) -> bool {
        self.0.composed.borrow().is_some()
    }

    fn semantics(&self) -> Option<Semantics> {
        Some(self.0.describe())
    }

    fn role(&self) -> Option<Role> {
        Some(Role::MultilineTextInput)
    }

    fn link_action(&self, index: usize) -> Option<Rc<dyn Fn()>> {
        let link = {
            let state = self.0.io.0.state.borrow();
            self.0.links(&state).into_iter().nth(index)?
        };
        let handler = self.0.handlers.borrow().link.clone()?;
        Some(Rc::new(move || handler(&link.address)))
    }
}

/// Draws one row.
struct RowView {
    view: Rc<View>,
    look: Rc<RefCell<Look>>,
}

impl Widget for RowView {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        // The palette comes from the view. Resolving a color here as well is what
        // makes a change of the theme draw the row again.
        ColorValue::Token(ColorToken("screen")).resolve(cx.theme);
        let look = self.look.borrow();
        let state = self.view.io.0.state.borrow();
        let Some(row) = state.emulator.grid().line(look.row) else {
            return;
        };
        let scale = window::scale();
        let snap = |at: f32| (at * scale).round() / scale;
        let origin = Point {
            x: snap(cx.rect.x0),
            y: snap(cx.rect.y0),
        };
        let mut shapes = self.view.shapes.borrow_mut();
        let palette = self.view.palette.get();
        match (&look.composed, state.emulator.grid().cursor.column) {
            (Some(text), column) => {
                let (row, cursor) = compose(row, text, column);
                let look = Look {
                    cursor: look.cursor.map(|look| CursorLook {
                        column: cursor,
                        shape: Shape::Bar,
                        ..look
                    }),
                    ..look.clone()
                };
                shapes.draw(&row, &look, &palette, origin, out);
            }
            (None, _) => shapes.draw(row, &look, &palette, origin, out),
        }
    }
}

/// Returns `row` with a text that is being composed at `column`, or as far left
/// of it as it needs to fit, and the column after that text.
fn compose(row: &Row, text: &str, column: usize) -> (Row, usize) {
    let columns = row.cells.len();
    let width = |character: char| character.width().unwrap_or(0);
    let whole: usize = text.chars().map(width).sum();
    let mut at = column.min(columns.saturating_sub(whole));
    let mut composed = Row::new(columns, Ink::DEFAULT);
    for (from, cell) in row.cells.iter().enumerate() {
        composed.put(from, *cell, row.extra(cell));
    }
    composed.erase(at, (at + whole).min(columns), Ink::DEFAULT);
    let flags = Flags::default().with_underline(Underline::Single);
    for character in text.chars() {
        let cells = width(character);
        if cells == 0 {
            if at > 0 {
                composed.mark(at - 1, character);
            }
            continue;
        }
        if at + cells > columns {
            break;
        }
        let cell = TextCell {
            character,
            flags,
            ..TextCell::default()
        };
        if cells > 1 {
            let lead = flags.with(Flags::WIDE);
            composed.put(
                at,
                TextCell {
                    flags: lead,
                    ..cell
                },
                None,
            );
            let tail = TextCell {
                character: '\0',
                flags: flags.with(Flags::TAIL),
                ..cell
            };
            composed.put(at + 1, tail, None);
        } else {
            composed.put(at, cell, None);
        }
        at += cells;
    }
    (composed, at.min(columns.saturating_sub(1)))
}

/// Shows the screen of a terminal and sends its input to the program.
///
/// The view takes no size of its own, so give it one, or let its parent stretch
/// it. The terminal has as many columns and rows as fit, and
/// [`TerminalIo::grid`] tells the app. Lines that were wrapped are wrapped
/// anew when the number of columns changes.
///
/// ```
/// use smudge_core::style::px;
/// use smudge_widgets::terminal::{TerminalExt, TerminalIo, terminal};
///
/// let io = TerminalIo::new();
/// let view = terminal(io.clone())
///     .on_title(|title| println!("{title}"))
///     .width(px(640.0))
///     .height(px(400.0));
/// ```
///
/// # Keys
///
/// All keys go to the program, also Tab, with these exceptions. On macOS the
/// Command key takes the place of Control and Shift for the first three.
///
/// - Control, Shift and C copies the selected text, and with V it pastes.
/// - Control, Shift and A selects everything.
/// - Control and Tab moves the focus out of the terminal, and with Shift
///   backward.
/// - Shift with Page Up, Page Down, Home or End scrolls through the history.
/// - Control, Shift and Space starts to select with the keyboard. The arrow
///   keys then move, and extend the selection with Shift. Enter copies it and
///   ends this, and Escape only ends it.
///
/// # Mouse
///
/// A drag selects text, a double click a word and a triple click a line.
/// Control, or Command on macOS, and a click opens a link through
/// [`TerminalExt::on_open_link`]. While the program asks for the mouse, it
/// gets all of this, unless Shift is held.
///
/// # What programs cannot do
///
/// The output of a program cannot reach the clipboard, open a link, start
/// anything, or make the terminal send text that the program chose. Nothing in
/// it makes the terminal panic or grow without bound.
///
/// # Style
///
/// Its style name is `terminal`. The font has to be monospace.
/// `--terminal-background`, `--terminal-foreground`, `--terminal-cursor` and
/// `--terminal-0` to `--terminal-15` set its colors, and `terminal::selection`
/// the one of a selected text.
#[track_caller]
pub fn terminal(io: TerminalIo) -> Element<TerminalView> {
    io.0.resting.set(false);
    let view = Rc::new(View::new(io));
    let new = || Rc::clone(&view);
    let (refresh, key, down, moved, up) = (new(), new(), new(), new(), new());
    let (hovered, dragged, lifted, cancelled, wheel) = (new(), new(), new(), new(), new());
    let (long, room, panned, commit, preedit) = (new(), new(), new(), new(), new());
    let (action, focus, hand) = (new(), new(), view.on_link.clone());
    Element::new(TerminalView(new()))
        .style_name("terminal")
        .default_stylesheet(stylesheet())
        .default_accessible_text(WidgetText::TERMINAL)
        .cursor(move || {
            Some(if hand.get() {
                Cursor::Pointer
            } else {
                Cursor::Text
            })
        })
        .describe_with(move || refresh.refresh())
        .on_key(move |event| key.key(event))
        .on_clipboard(move |asked| action.clipboard(asked))
        .on_ime_commit(move |text| {
            *commit.composed.borrow_mut() = None;
            commit.type_text(text.as_bytes());
            commit.io.show();
        })
        .on_ime_preedit(move |text, _| {
            *preedit.composed.borrow_mut() = (!text.is_empty()).then(|| text.into());
            preedit.io.show();
        })
        .on_focus(move |focused| {
            if !focused {
                *focus.composed.borrow_mut() = None;
            }
            focus.focused.set_if_new(focused);
        })
        .on_button_down(move |event| down.button_down(event))
        .on_button_move(move |event| match moved.held.get() {
            Held::Select => moved.drag(event.position),
            Held::Program(button) => {
                let cell = moved.cell_at(event.position, 0.0);
                if moved.under.replace(Some(cell)) != Some(cell) {
                    let held = event.modifiers;
                    moved.report(MouseAct::Move, Some(button), held, event.position);
                }
            }
            Held::None => {}
        })
        .on_button_up(move |event| {
            let held = up.held.get();
            up.release();
            match held {
                Held::Program(button) => {
                    let held = event.modifiers;
                    up.report(MouseAct::Release, Some(button), held, event.position);
                }
                Held::Select => up.offer(),
                Held::None => {}
            }
            up.io.show();
        })
        .on_hover(move |on| {
            if !on {
                hovered.hover(None);
            }
        })
        .on_long_press(move |at| {
            long.select(at, Unit::Word);
            long.held.set(Held::Select);
            long.io.show();
        })
        .on_pointer_move(move |at| {
            if dragged.held.get() == Held::Select {
                dragged.drag(at);
            } else if dragged.held.get() == Held::None {
                dragged.hover(Some(at));
            }
        })
        .on_pointer_up(move |_| lifted.release())
        .on_pointer_cancel(move || cancelled.release())
        .on_wheel(move |delta| wheel.wheel(delta))
        .on_pan(
            move || {
                let state = room.io.0.state.borrow();
                let height = room.shapes.borrow().metrics().height;
                let grid = state.emulator.grid();
                let top = state.shown_top();
                let rows = |rows: u64| rows as f32 * height;
                let (up, down) = (rows(top - grid.numbers().start), rows(grid.top() - top));
                Rect::new(0.0, -up, 0.0, down)
            },
            move |step| {
                let height = panned.shapes.borrow().metrics().height;
                if height > 0.0 && step.y.is_finite() {
                    let whole = panned.pan.get() + step.y / height;
                    panned.pan.set(whole.fract());
                    panned.io.0.state.borrow_mut().scroll(whole as i64);
                    panned.io.show();
                }
            },
        )
        .child(screen(&view))
        .child(scrollbar(&view))
}

/// Holds the rows, and moves them when the text scrolls.
fn screen(view: &Rc<View>) -> Element<Panel> {
    let (rows, offset, owner) = (view.rows.clone(), view.offset.clone(), Rc::clone(view));
    panel()
        .clip(true)
        .width(pct(100.0))
        .height(pct(100.0))
        .scroll_offset(move || Point {
            x: 0.0,
            y: offset.get(),
        })
        .child(
            for_each(
                move || (0..rows.get()).collect(),
                |at| *at,
                move |at| row_view(&owner, at),
            )
            .width(px(0.0))
            .height(px(0.0)),
        )
}

fn row_view(view: &Rc<View>, at: usize) -> Element<RowView> {
    let slot = view.slot(at);
    let (top, changed) = (slot.top, slot.changed);
    let (width, height) = (view.row_size.clone(), view.row_size.clone());
    Element::new(RowView {
        view: Rc::clone(view),
        look: slot.look,
    })
    .absolute()
    .inset(move || Edges {
        left: px(0.0),
        top: px(top.get()),
        right: Length::Auto,
        bottom: Length::Auto,
    })
    .width(move || px(width.get().0))
    .height(move || px(height.get().1))
    .repaint_with(move || changed.with(|_| ()))
}

fn scrollbar(view: &Rc<View>) -> Element<impl Widget + use<>> {
    let track = RwSignal::new(0.0_f32);
    let (measure, press_track) = (track.clone(), track.clone());
    let (length, start) = (track.clone(), track);
    let (bar, length_bar, start_bar) = (view.bar.clone(), view.bar.clone(), view.bar.clone());
    // How far below the top of the thumb it is held.
    let grab = Rc::new(Cell::new(0.0_f32));
    let held = Rc::clone(&grab);
    let go = {
        let view = Rc::clone(view);
        let track = press_track.clone();
        move |y: f32| {
            let bar = view.bar.read(|bar| *bar);
            let track = track.read(|track| *track);
            let (_, length) = bar.thumb(track);
            let share = (y / (track - length).max(1.0)).clamp(0.0, 1.0);
            let above = (share * (bar.all - bar.shown) as f32).round() as i64;
            let mut state = view.io.0.state.borrow_mut();
            state.scroll(above - bar.above as i64);
            drop(state);
            view.io.show();
        }
    };
    let drag = go.clone();
    let press_bar = view.bar.clone();
    measured(move |_, content| measure.set_if_new(content.height()))
        .style_name("scrollbar")
        .default_stylesheet(crate::default_stylesheet())
        .class("vertical")
        .absolute()
        .inset(Edges {
            left: Length::Auto,
            top: px(0.0),
            right: px(0.0),
            bottom: px(0.0),
        })
        .cursor(Some(Cursor::Default))
        .keeps_focus()
        .keep_pointer_drag()
        .hidden(move || bar.with(|bar| bar.all <= bar.shown))
        .on_button_down(move |event| {
            if event.button != PointerButton::Primary {
                return Handled::No;
            }
            let y = event.position.y;
            let (start, length) = press_bar.read(|bar| bar.thumb(press_track.read(|t| *t)));
            if (start..start + length).contains(&y) {
                grab.set(y - start);
            } else {
                grab.set(length * 0.5);
                go(y - length * 0.5);
            }
            Handled::Yes
        })
        .on_button_move(move |event| drag(event.position.y - held.get()))
        .child(
            panel()
                .style_name("scrollbar-thumb")
                .shrink(0.0)
                .margin(px(0.0))
                .height(move || px(length_bar.get().thumb(length.get()).1))
                .absolute()
                .inset(move || Edges {
                    left: px(2.0),
                    top: px(start_bar.get().thumb(start.get()).0),
                    right: px(2.0),
                    bottom: Length::Auto,
                }),
        )
}

/// The builder methods that a [`terminal`] adds to its element.
pub trait TerminalExt: Sized {
    /// Sets how many rows that scrolled out of the screen stay, 10,000 without
    /// this. The oldest go first.
    ///
    /// ```
    /// use smudge_widgets::terminal::{TerminalExt, TerminalIo, terminal};
    ///
    /// let log = terminal(TerminalIo::new()).scrollback(1_000);
    /// ```
    fn scrollback(self, rows: usize) -> Self;

    /// Runs `handler` with the title when the program sets one. It is one line
    /// of at most 256 characters. Titles that follow each other within a frame
    /// arrive as the last one of them.
    ///
    /// The program chooses the text, so do not take it for more than a title.
    fn on_title(self, handler: impl Fn(&str) + 'static) -> Self;

    /// Runs `handler` with the address when the user opens a link. Without a
    /// handler no link opens.
    ///
    /// The program chooses the address, and the text on the screen can say
    /// something else. Check it, or ask the user, before you open it.
    fn on_open_link(self, handler: impl Fn(&str) + 'static) -> Self;

    /// Runs `handler` when the program rings the bell, at most once in a frame.
    fn on_bell(self, handler: impl Fn() + 'static) -> Self;

    /// Runs `handler` with a count of bytes when a key or a paste was dropped,
    /// because the program does not read what waits for it.
    fn on_refused_input(self, handler: impl Fn(usize) + 'static) -> Self;
}

struct ScrollbackKey;
struct TitleKey;
struct LinkKey;
struct BellKey;
struct RefusedKey;

impl TerminalExt for Element<TerminalView> {
    fn scrollback(self, rows: usize) -> Self {
        self.bind(ScrollbackKey, Value::Static(rows), |terminal, rows| {
            let mut state = terminal.0.io.0.state.borrow_mut();
            state.emulator.set_limit(rows);
            state.scroll(0);
            Dirty::Paint
        })
    }

    fn on_title(self, handler: impl Fn(&str) + 'static) -> Self {
        let handler: TextHandler = Rc::new(handler);
        self.bind(TitleKey, Value::Static(handler), |terminal, handler| {
            terminal.0.handlers.borrow_mut().title = Some(handler);
            Dirty::Clean
        })
    }

    fn on_open_link(self, handler: impl Fn(&str) + 'static) -> Self {
        let handler: TextHandler = Rc::new(handler);
        self.bind(LinkKey, Value::Static(handler), |terminal, handler| {
            terminal.0.handlers.borrow_mut().link = Some(handler);
            Dirty::Clean
        })
    }

    fn on_bell(self, handler: impl Fn() + 'static) -> Self {
        let handler: Rc<dyn Fn()> = Rc::new(handler);
        self.bind(BellKey, Value::Static(handler), |terminal, handler| {
            terminal.0.handlers.borrow_mut().bell = Some(handler);
            Dirty::Clean
        })
    }

    fn on_refused_input(self, handler: impl Fn(usize) + 'static) -> Self {
        let handler: CountHandler = Rc::new(handler);
        self.bind(RefusedKey, Value::Static(handler), |terminal, handler| {
            *terminal.0.io.0.refused.borrow_mut() = Some(handler);
            Dirty::Clean
        })
    }
}

/// Returns the default look of terminals, which only apps with one load.
fn stylesheet() -> Stylesheet {
    thread_local! {
        static TERMINAL: Stylesheet = Stylesheet::parse_default(
            "smudge-widgets/terminal.css",
            include_str!("terminal.css"),
        );
    }
    TERMINAL.with(Clone::clone)
}
