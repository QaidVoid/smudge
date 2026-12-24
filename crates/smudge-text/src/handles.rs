//! Selecting by touch in an editing widget: what a tap, a long press and a
//! drag of a finger do, and the handles that hang under the caret or under
//! the ends of a selection.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::Element;
use smudge_core::geometry::{Corners, Point, Rect};
use smudge_core::input::{Drag, Handled, PointerKind, TextTouch, event_time, finger_drag};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, px};
use smudge_core::theme::{ColorToken, ColorValue};
use smudge_core::timer::{self, TimerHandle};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use web_time::Instant;

use crate::CaretRange;
use crate::chrome::{
    InputChrome, distance_squared, handle_button, handle_release, handle_wheel, layout_position,
    offer_selection, scroll_room,
};
use crate::input::Lead;

/// The side of the square that a finger grabs a handle in, in logical pixels.
pub(crate) const GRAB: f32 = 48.0;

/// The radius of the round part of a handle, in logical pixels.
const RADIUS: f32 = 10.0;

/// How far below the line a finger drags a handle at the least, once it moved
/// down, so that it does not cover the text, in logical pixels.
const CLEAR: f32 = 17.0;

/// How long after a tap a second one makes a double tap, when the handle of
/// the caret lies in its way.
const DOUBLE_TAP: Duration = Duration::from_millis(300);

/// How long the handle of the caret stays.
const CARET_TIME: Duration = Duration::from_secs(4);

/// How long after a copy a tap opens the menu, for a paste.
const COPIED: Duration = Duration::from_secs(15);

thread_local! {
    /// When a text was copied last that no edit followed.
    static LAST_COPY: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// How far a finger moves before it is no tap any more, in logical pixels.
const SLOP: f32 = 8.0;

/// How long a drag rests at a place that it returns to when the finger rolls
/// as it lifts.
const RESTS: Duration = Duration::from_millis(200);

/// How long before the end of the drag such a roll begins at the most.
const ROLLS: Duration = Duration::from_millis(150);

/// How far from the middle of its line a dragged end leaves it, in lines.
const LEAVES: f32 = 0.75;

/// How near to the edge of the field a drag scrolls it, in logical pixels.
const EDGE: f32 = 16.0;

/// How far past that a drag still speeds the scroll up, in logical pixels.
const REACH: f32 = 116.0;

/// How fast the text scrolls for each logical pixel a drag is past that, in
/// logical pixels per second.
const RATE: f32 = 12.5;

/// What a finger drags.
#[derive(Clone, Copy, PartialEq)]
enum Dragged {
    /// The selection a long press made, by whole words.
    Words,
    Caret,
    /// The last end of the selection, or the first.
    End(bool),
}

/// Which handles show.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    None,
    Caret,
    Selection,
}

/// Which way a handle hangs from the text.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    /// Below it, as under the caret.
    Middle,
    /// To the left, away from text that begins at its right.
    Left,
    /// To the right, away from text that ends at its left.
    Right,
}

/// What an editing widget keeps to be edited by touch.
pub(crate) struct Handles {
    /// Whether a finger made the last press.
    finger: Cell<bool>,
    /// Whether a long press or a double tap selects everything.
    pub(crate) whole: Cell<bool>,
    /// Where a finger pressed that may still tap, relative to the widget.
    pub(crate) press: Cell<Option<Point>>,
    /// Where a finger tapped last, relative to the widget, and when.
    tapped: Cell<Option<(Point, Instant)>>,
    dragged: Cell<Option<Dragged>>,
    /// Whether the press that ended last dragged something.
    drew: Cell<bool>,
    /// Where the finger is, relative to the widget.
    at: Cell<Point>,
    /// Where it was when the drag began.
    from: Cell<Point>,
    /// Whether that counts on a handle right under the text, which it is not
    /// at the bottom of the window. The first move of the drag corrects it.
    guessed: Cell<bool>,
    /// From the finger to the text it drags, which stays in sight above it.
    lift: Cell<Point>,
    lead: Cell<Lead>,
    rests: Rests<CaretRange>,
    /// The part of the widget that shows, and the window, both relative to
    /// the widget.
    view: Cell<(Rect, Rect)>,
    shown: Cell<Shown>,
    /// The selection the handles belong to. Any other one hides them.
    range: Cell<CaretRange>,
    /// Whether the person wants the menu for that selection.
    menu: Cell<bool>,
    /// Whether a finger holds the handle of the caret and has not moved it.
    still: Cell<bool>,
    /// The two handles, once the first one shows.
    hung: OnceCell<[Hung; 2]>,
    /// Hides the handle of the caret.
    rest: RefCell<Option<TimerHandle>>,
    /// Scrolls the text while a drag is at the edge, and when it last did.
    scroll: RefCell<Option<TimerHandle>>,
    scrolled: Cell<Option<Instant>>,
}

/// One handle.
pub(crate) struct Hung {
    /// Whether it shows.
    pub(crate) open: RwSignal<bool>,
    /// Where the text ends that it hangs under, relative to the widget, and
    /// which way it hangs.
    pub(crate) place: RwSignal<(Rect, Look)>,
}

impl Hung {
    /// Creates the handles of the first and the last end.
    pub(crate) fn pair() -> [Hung; 2] {
        [(); 2].map(|()| Hung {
            open: RwSignal::new(false),
            place: RwSignal::new((Rect::default(), Look::Middle)),
        })
    }

    /// Hangs the handle under a selection that ends in `end`, or hides it. It
    /// is the `last` end or the first one, of text that reads to the left when
    /// `rtl` is set.
    pub(crate) fn put(&self, last: bool, end: Option<(Rect, bool)>) {
        if let Some((rect, rtl)) = end {
            let look = if last == rtl { Look::Left } else { Look::Right };
            set(&self.place, (rect, look));
        }
        set(&self.open, end.is_some());
    }

    /// Returns how far the finger is from the round part of the handle.
    fn away(&self, finger: Point) -> f32 {
        let (rect, look) = self.place.read(|place| *place);
        let side = if look == Look::Left { -RADIUS } else { RADIUS };
        let middle = Point {
            x: rect.x0 + side,
            y: rect.y1 + RADIUS,
        };
        distance_squared(finger, middle)
    }
}

/// Returns which of two handles over each other the finger is nearer to that
/// pressed the box of the handle `at` at `position`.
pub(crate) fn nearer(hung: &[Hung; 2], at: usize, position: Point) -> usize {
    let finger = pressed_at(&hung[at], position);
    let other = &hung[1 - at];
    if other.open.read(|open| *open) && other.away(finger) < hung[at].away(finger) {
        1 - at
    } else {
        at
    }
}

/// Returns where a finger is that pressed the box of a handle at `position`,
/// relative to the widget.
fn pressed_at(hung: &Hung, position: Point) -> Point {
    let root = hung.place.read(|place| place.0);
    Point {
        x: root.x0 + position.x - GRAB * 0.5,
        y: root.y1 + position.y,
    }
}

/// Where a drag rests, so that a finger that rolls as it lifts does not change
/// what it dragged. All places are relative to where the finger went down.
pub(crate) struct Rests<R> {
    /// Where the finger is.
    at: Cell<Point>,
    /// Where it was before its last move, unless something scrolled since.
    left: Cell<Option<Point>>,
    /// When the drag last changed the selection.
    changed: Cell<Option<Instant>>,
    /// The selection that rested last in this drag, with where the finger was
    /// and when it left.
    rested: Cell<Option<(R, Point, Instant)>>,
}

impl<R> Rests<R> {
    /// Creates the state without a drag.
    pub(crate) fn new() -> Rests<R> {
        Rests {
            at: Cell::new(Point::default()),
            left: Cell::new(None),
            changed: Cell::new(None),
            rested: Cell::new(None),
        }
    }

    /// Begins a drag, which rests from now on.
    pub(crate) fn start(&self) {
        self.at.set(Point::default());
        self.left.set(None);
        self.changed.set(Some(timer::now()));
        self.rested.set(None);
    }

    /// Notes that the finger is at `at`. At the same place as before, the drag
    /// goes on because something scrolled.
    pub(crate) fn moved(&self, at: Point) {
        let before = self.at.replace(at);
        self.left.set((before != at).then_some(before));
    }

    /// Notes that the drag changed the selection from `before`. A scroll that
    /// did it leaves no rest to go back to.
    pub(crate) fn change(&self, before: R) {
        let now = timer::now();
        let since = self.changed.replace(Some(now));
        match self.left.get() {
            None => self.rested.set(None),
            Some(left)
                if since.is_some_and(|since| now.saturating_duration_since(since) >= RESTS) =>
            {
                self.rested.set(Some((before, left, now)));
            }
            Some(_) => {}
        }
    }

    /// Returns the selection to go back to when the finger only rolled a
    /// little from there as it lifted.
    pub(crate) fn back(&self) -> Option<R> {
        let (before, from, left) = self.rested.take()?;
        (timer::now().saturating_duration_since(left) < ROLLS
            && distance_squared(from, self.at.get()) <= SLOP * SLOP)
            .then_some(before)
    }
}

/// A finger that drags text.
pub(crate) struct Pull {
    /// Where the finger is.
    pub(crate) at: Point,
    /// How far down it went since the drag began.
    pub(crate) down: f32,
    /// The top and the bottom of the line that has what it drags.
    pub(crate) line: (f32, f32),
    /// Whether the text has more than one line.
    pub(crate) rows: bool,
    /// Whether it holds a handle.
    pub(crate) handle: bool,
}

impl Pull {
    /// Returns how far from the finger the text is that it drags, which was
    /// `lift` until now.
    ///
    /// The end of a handle stays above the finger. When the finger was so high
    /// on the handle that it covers the text, the text waits for it to move
    /// down. A selection that a long press made lies under the finger until it
    /// leaves the line, and from there on above it.
    pub(crate) fn lift(&self, mut lift: Point) -> Point {
        let (middle, height) = self.row();
        let farthest = -(height * 0.5 + CLEAR);
        let waits = lift != Point::default() || (self.rows && self.at.y - middle > height * LEAVES);
        if waits && self.at.y + lift.y > middle && lift.y > farthest {
            lift.y = (middle - self.at.y).max(farthest);
        } else if self.rows && !self.handle {
            let up = self.down + height * LEAVES;
            lift.y = lift.y.min(up.max(farthest));
        }
        lift
    }

    /// Returns whether what the finger drags stays on its line when it would
    /// go to `y`. It leaves the line only once it is a quarter into another
    /// one.
    pub(crate) fn stays(&self, y: f32) -> bool {
        let (middle, height) = self.row();
        (y - middle).abs() <= height * LEAVES
    }

    fn row(&self) -> (f32, f32) {
        ((self.line.0 + self.line.1) * 0.5, self.line.1 - self.line.0)
    }
}

impl Handles {
    pub(crate) fn new() -> Handles {
        Handles {
            finger: Cell::new(false),
            whole: Cell::new(false),
            press: Cell::new(None),
            tapped: Cell::new(None),
            dragged: Cell::new(None),
            drew: Cell::new(false),
            at: Cell::new(Point::default()),
            from: Cell::new(Point::default()),
            guessed: Cell::new(false),
            lift: Cell::new(Point::default()),
            lead: Cell::new(Lead::default()),
            rests: Rests::new(),
            view: Cell::new((Rect::default(), Rect::default())),
            shown: Cell::new(Shown::None),
            range: Cell::new(CaretRange::default()),
            menu: Cell::new(false),
            still: Cell::new(false),
            hung: OnceCell::new(),
            rest: RefCell::new(None),
            scroll: RefCell::new(None),
            scrolled: Cell::new(None),
        }
    }

    /// Takes a press of a finger, which places the caret only once it is
    /// lifted, and returns whether it was one.
    pub(crate) fn take_press(&self, position: Point) -> bool {
        self.press.set(self.finger.get().then_some(position));
        self.finger.get()
    }

    /// Returns what a platform follows. The menu waits while a finger drags
    /// and while another window has the focus.
    pub(crate) fn touch(&self, chrome: &InputChrome) -> TextTouch {
        if self.dragged.get().is_some() {
            TextTouch::Drags
        } else if self.menu.get()
            && chrome.active.get()
            && chrome.editor.caret_range() == self.range.get()
        {
            TextTouch::Menu
        } else {
            TextTouch::Idle
        }
    }

    pub(crate) fn close_menu(&self) {
        self.menu.set(false);
    }

    fn open_menu(&self, chrome: &InputChrome) {
        self.range.set(chrome.editor.caret_range());
        self.menu.set(true);
    }

    /// Hangs the handles off a selection that the menu or the keyboard made.
    pub(crate) fn select(&self, chrome: &InputChrome) {
        self.rest.take();
        self.show(chrome, Shown::Selection);
    }

    /// Hides the handles and closes the menu, as everything but a finger does
    /// that edits the text or moves the caret.
    pub(crate) fn hide(&self) {
        self.close_menu();
        self.put_away();
    }

    /// Hides the handles and leaves the menu as it is.
    fn put_away(&self) {
        self.still.set(false);
        self.shown.set(Shown::None);
        self.rest.take();
        self.scroll.take();
        self.dragged.set(None);
        self.close();
    }

    /// Ends the drag and takes the handles away while another window has the
    /// focus. The handles and the menu of a selection come back with it.
    pub(crate) fn pause(&self) {
        if self.shown.get() != Shown::Selection {
            self.hide();
        }
        self.press.set(None);
        self.scroll.take();
        self.dragged.set(None);
        self.close();
    }

    fn close(&self) {
        for hung in self.hung.get().into_iter().flatten() {
            set(&hung.open, false);
        }
    }

    fn hung(&self) -> &[Hung; 2] {
        self.hung.get_or_init(Hung::pair)
    }

    /// Hangs the handles under the text as it lies in `content` now.
    pub(crate) fn place(&self, chrome: &InputChrome, content: Rect) {
        if self.shown.get() == Shown::None && !self.menu.get() {
            return;
        }
        if chrome.editor.caret_range() != self.range.get() {
            self.hide();
            return;
        }
        if self.shown.get() == Shown::None {
            return;
        }
        let Some(hung) = self.hung.get().filter(|_| chrome.active.get()) else {
            return;
        };
        let (text, inset) = (layout_position(chrome, Point::default()), chrome.inset());
        let ends = chrome.editor.selection_ends();
        for (at, (end, rtl)) in ends.into_iter().enumerate() {
            let selection = self.shown.get() == Shown::Selection;
            let look = match (selection, (at == 0) != rtl) {
                (false, _) => Look::Middle,
                (true, true) => Look::Left,
                (true, false) => Look::Right,
            };
            let rect = Rect::new(
                end.x0 - text.0,
                end.y0 - text.1,
                end.x0 - text.0,
                end.y1 - text.1,
            );
            let middle = (rect.y0 + rect.y1) * 0.5 - inset.y;
            let x = rect.x0 - inset.x;
            let seen = (-1.0..=content.width() + 1.0).contains(&x)
                && (0.0..=content.height()).contains(&middle);
            let held = match self.dragged.get() {
                Some(Dragged::Caret) => at == 0,
                Some(Dragged::End(last)) => at == usize::from(last),
                _ => false,
            };
            set(&hung[at].place, (rect, look));
            set(&hung[at].open, (at == 0 || selection) && (seen || held));
        }
    }

    fn show(&self, chrome: &InputChrome, shown: Shown) {
        self.shown.set(shown);
        self.range.set(chrome.editor.caret_range());
        chrome.follow_caret.set(self.dragged.get().is_none());
    }
}

/// Notes that a text was copied, or that an edit followed.
pub(crate) fn copied(waits: bool) {
    LAST_COPY.set(waits.then(timer::now));
}

/// Writes `value` when it is another one, so nothing wakes up for the same.
pub(crate) fn set<T: Copy + PartialEq + 'static>(signal: &RwSignal<T>, value: T) {
    if signal.read(|old| *old != value) {
        signal.set(value);
    }
}

/// Lets a finger select in `field`, and hangs the handles off it.
pub(crate) fn by_touch<W: Widget>(field: Element<W>, chrome: &Rc<InputChrome>) -> Element<W> {
    let (press, long, moves) = (Rc::clone(chrome), Rc::clone(chrome), Rc::clone(chrome));
    let (room, pan) = (Rc::clone(chrome), Rc::clone(chrome));
    let (touched, hung) = (Rc::clone(chrome), Rc::clone(chrome));
    field
        .on_button_down(move |event| {
            let finger = event.pointer.kind == PointerKind::Touch;
            press.handles.finger.set(finger);
            handle_button(&press, event)
        })
        .on_long_press(move |position| long_press(&long, position))
        .on_drag(move |step| {
            drag(&moves, step);
            Handled::No
        })
        .on_pan(
            move || scroll_room(&room),
            move |step| {
                handle_wheel(&pan, step);
            },
        )
        .late_overlays(
            move || {
                touched.edits.get();
                touched.handles.shown.get() != Shown::None
            },
            move |mut field| {
                for (at, Hung { open, place }) in hung.handles.hung().iter().enumerate() {
                    let (place, chrome) = (place.clone(), Rc::clone(&hung));
                    field = field.touch_handle(
                        open.clone(),
                        move || place.get().0,
                        move || handle(&chrome, at),
                    );
                }
                hung.place_before_paint();
                field
            },
        )
}

fn handle(chrome: &Rc<InputChrome>, at: usize) -> Element<Panel> {
    let place = chrome.handles.hung()[at].place.clone();
    let (chrome, lifted, lost) = (Rc::clone(chrome), Rc::clone(chrome), Rc::clone(chrome));
    knob(place, |knob| {
        knob.on_pointer_down(move |position| grab(&chrome, at, position))
            .on_pointer_up(move |_| toggle_menu(&lifted))
            .on_pointer_cancel(move || handle_cancel(&lost))
    })
}

/// Builds a handle that `hears` a finger. Its box hangs from a node without a
/// size, so an edge at the side of the window cuts the handle and does not push
/// it away from the text. At the bottom it moves up as far as a finger needs to
/// reach it.
pub(crate) fn knob(
    place: RwSignal<(Rect, Look)>,
    hears: impl FnOnce(Element<Knob>) -> Element<Knob>,
) -> Element<Panel> {
    panel().width(px(0.0)).height(px(0.0)).child(hears(
        Element::new(Knob { look: Look::Middle })
            .absolute()
            .inset(Edges {
                left: px(-GRAB * 0.5),
                top: px(0.0),
                ..Edges::all(Length::auto())
            })
            .width(px(GRAB))
            .height(px(GRAB))
            .bind(
                LookKey,
                move || place.get().1,
                |knob, look| {
                    knob.look = look;
                    Dirty::Paint
                },
            )
            .keep_pointer_drag()
            .keeps_focus(),
    ))
}

struct LookKey;

/// The handle itself.
pub(crate) struct Knob {
    look: Look,
}

impl Widget for Knob {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let color = ColorValue::from(ColorToken::ACCENT).resolve(cx.theme);
        let (x, y) = ((cx.rect.x0 + cx.rect.x1) * 0.5, cx.rect.y0);
        let mut radius = Corners::all(RADIUS);
        let (left, top) = match self.look {
            Look::Middle => {
                out.push(PaintOp::FillRect {
                    rect: Rect::new(x - 1.0, y, x + 1.0, y + RADIUS),
                    radius: Corners::ZERO,
                    color,
                });
                (x - RADIUS, y + 4.0)
            }
            Look::Left => {
                radius.top_right = 0.0;
                (x - 2.0 * RADIUS, y)
            }
            Look::Right => {
                radius.top_left = 0.0;
                (x, y)
            }
        };
        out.push(PaintOp::FillRect {
            rect: Rect::new(left, top, left + 2.0 * RADIUS, top + 2.0 * RADIUS),
            radius,
            color,
        });
    }
}

/// Places the caret where a finger tapped, or ends its drag.
pub(crate) fn handle_lift(chrome: &Rc<InputChrome>) {
    if let Some(position) = chrome.handles.press.take() {
        let (x, y) = text_point(chrome, position);
        chrome.editor.move_to_point(x, y);
        show_caret(chrome);
        chrome.handles.tapped.set(Some((position, event_time())));
        if LAST_COPY
            .get()
            .is_some_and(|copied| timer::now().saturating_duration_since(copied) <= COPIED)
        {
            chrome.handles.open_menu(chrome);
        }
    }
    if chrome.dragging.get() {
        offer_selection(chrome);
    }
    handle_release(chrome);
}

/// Ends the press of a finger that was not lifted, which asks for no menu.
pub(crate) fn handle_cancel(chrome: &InputChrome) {
    handle_release(chrome);
    chrome.handles.still.set(false);
    if chrome.handles.drew.take() {
        chrome.handles.close_menu();
    }
}

/// Opens the menu or closes it after a finger tapped the handle of the caret.
fn toggle_menu(chrome: &InputChrome) {
    let handles = &chrome.handles;
    if handles.still.take() {
        if handles.menu.get() {
            handles.close_menu();
        } else {
            handles.open_menu(chrome);
        }
    }
}

/// Selects the word under a finger that rests or taps for the second time, or
/// places the caret beside the text. The drag that may follow goes on from
/// there, and the menu opens after it, unless two taps selected nothing.
fn long_press(chrome: &Rc<InputChrome>, position: Point) {
    let handles = &chrome.handles;
    handles.press.set(None);
    let twice = handles
        .tapped
        .take()
        .is_some_and(|(_, lifted)| event_time().saturating_duration_since(lifted) <= DOUBLE_TAP);
    if chrome.holds_press() {
        return;
    }
    let (x, y) = text_point(chrome, position);
    let words = chrome.editor.select_word_under(x, y, handles.whole.get());
    show_caret(chrome);
    handles.rest.take();
    handles.guessed.set(false);
    handles.rests.start();
    handles.at.set(position);
    handles.from.set(position);
    handles.lift.set(Point::default());
    if words {
        handles.dragged.set(Some(Dragged::Words));
        handles.show(chrome, Shown::Selection);
    } else {
        handles.dragged.set(Some(Dragged::Caret));
    }
    if words || !twice {
        handles.open_menu(chrome);
    }
}

/// Shows the caret after a finger moved it, with its handle for a while.
fn show_caret(chrome: &Rc<InputChrome>) {
    chrome.handles.hide();
    chrome.moved();
    if !chrome.editor.is_empty() {
        chrome.handles.show(chrome, Shown::Caret);
        hide_later(chrome);
    }
}

/// Hides the handle of the caret once it rested long enough. The menu stays.
fn hide_later(chrome: &Rc<InputChrome>) {
    let weak = Rc::downgrade(chrome);
    *chrome.handles.rest.borrow_mut() = Some(timer::after_cancellable(CARET_TIME, move || {
        if let Some(chrome) = weak.upgrade() {
            chrome.handles.put_away();
        }
    }));
}

/// Starts the drag of the handle `at`, or of the other one when that is
/// nearer to the finger and the two lie over each other.
///
/// The handle of the caret comes up right under a tap, so a press on it soon
/// after is the second tap of a double tap.
fn grab(chrome: &Rc<InputChrome>, at: usize, position: Point) {
    let handles = &chrome.handles;
    let hung = handles.hung();
    handles.guessed.set(true);
    let finger = pressed_at(&hung[at], position);
    if let Some((tap, lifted)) = handles.tapped.get()
        && handles.shown.get() == Shown::Caret
        && event_time().saturating_duration_since(lifted) <= DOUBLE_TAP
    {
        long_press(chrome, tap);
        handles.guessed.set(true);
        handles.at.set(finger);
        handles.from.set(finger);
        handles.lift.set(Point {
            x: tap.x - finger.x,
            y: tap.y - finger.y,
        });
        return;
    }
    handles.tapped.take();
    let mut held = at;
    if handles.shown.get() == Shown::Selection {
        held = nearer(hung, at, position);
        chrome.editor.hold_end(held == 1);
        handles.range.set(chrome.editor.caret_range());
        handles.dragged.set(Some(Dragged::End(held == 1)));
    } else {
        handles.rest.take();
        handles.still.set(true);
        handles.dragged.set(Some(Dragged::Caret));
    }
    let rect = hung[held].place.read(|place| place.0);
    handles.rests.start();
    handles.at.set(finger);
    handles.from.set(finger);
    handles.lead.set(Lead::default());
    handles.lift.set(Point {
        x: rect.x0 - finger.x,
        y: (rect.y0 + rect.y1) * 0.5 - finger.y,
    });
}

/// Follows the drag of a finger.
fn drag(chrome: &Rc<InputChrome>, step: Drag) {
    let handles = &chrome.handles;
    match step {
        Drag::Moved(at) => {
            if handles
                .press
                .get()
                .is_some_and(|from| distance_squared(from, at) > SLOP * SLOP)
            {
                handles.press.set(None);
            }
            if handles.dragged.get().is_some() {
                handles.at.set(at);
                if let Some(finger) = finger_drag() {
                    handles.rests.moved(finger.went);
                    if handles.guessed.take() {
                        let from = handles.from.get();
                        let up = from.y - (at.y - finger.went.y);
                        let lift = handles.lift.get();
                        handles.from.set(Point {
                            y: from.y - up,
                            ..from
                        });
                        handles.lift.set(Point {
                            y: lift.y + up,
                            ..lift
                        });
                    }
                    handles.view.set((finger.shown, finger.window));
                    if finger.went.x.hypot(finger.went.y) > SLOP {
                        handles.still.set(false);
                    }
                }
                extend(chrome);
                scroll_at_edge(chrome);
            }
        }
        Drag::Ended => {
            handles.scroll.take();
            settle(chrome);
            let dragged = handles.dragged.take();
            handles.drew.set(dragged.is_some());
            if matches!(dragged, Some(Dragged::End(_))) {
                handles.open_menu(chrome);
            }
            if dragged.is_some() && handles.shown.get() == Shown::Caret {
                hide_later(chrome);
            }
        }
        _ => {}
    }
}

/// Goes back to where the drag rested when the finger only rolled a little
/// from there as it lifted.
fn settle(chrome: &InputChrome) {
    let handles = &chrome.handles;
    if handles.dragged.get().is_some()
        && let Some(range) = handles.rests.back()
        && chrome.editor.caret_range() != range
    {
        chrome.editor.set_caret_range(range);
        chrome.moved();
        handles.show(chrome, handles.shown.get());
    }
}

/// Moves what the finger drags to where the finger is, as [`Pull`] says. It
/// leaves its line at once when that is out of sight.
fn extend(chrome: &InputChrome) {
    let handles = &chrome.handles;
    let Some(dragged) = handles.dragged.get() else {
        return;
    };
    let line = chrome.editor.focus_box();
    let (_, top) = layout_position(chrome, Point::default());
    let (middle, height) = ((line.y0 + line.y1) * 0.5 - top, line.y1 - line.y0);
    let at = handles.at.get();
    let pull = Pull {
        at,
        down: at.y - handles.from.get().y,
        line: (line.y0 - top, line.y1 - top),
        rows: chrome.scrolls_vertically,
        handle: matches!(dragged, Dragged::End(_)),
    };
    let lift = pull.lift(handles.lift.get());
    handles.lift.set(lift);
    let (area, view) = (chrome.inside(), handles.view.get().0);
    let across = (area.x0.max(view.x0), area.x1.min(view.x1));
    let down = (
        area.y0.max(view.y0 + height * 0.5),
        area.y1.min(view.y1 - height * 0.5),
    );
    let mut target = Point {
        x: held_to(at.x + lift.x, across),
        y: held_to(at.y + lift.y, down),
    };
    if pull.stays(target.y) && (held_to(middle, down) - middle).abs() < 1.0 {
        target.y = middle;
    }
    let (x, y) = text_point(chrome, target);
    let before = chrome.editor.caret_range();
    match dragged {
        Dragged::Words => chrome.editor.extend_to_point(x, y),
        Dragged::Caret => chrome.editor.move_to_point(x, y),
        Dragged::End(_) => {
            let lead = chrome.editor.drag_end(x, y, handles.lead.get());
            handles.lead.set(lead);
        }
    }
    if chrome.editor.caret_range() != before {
        handles.still.set(false);
        handles.rests.change(before);
        chrome.moved();
        handles.show(chrome, handles.shown.get());
    }
}

/// Holds `value` between two ends, or in their middle when they cross.
fn held_to(value: f32, (start, end): (f32, f32)) -> f32 {
    if start <= end {
        value.clamp(start, end)
    } else {
        (start + end) * 0.5
    }
}

/// Keeps the text scrolling while the finger, or what it drags, is at an edge
/// of the field or past it, and lets the drag follow.
fn scroll_at_edge(chrome: &Rc<InputChrome>) {
    let handles = &chrome.handles;
    if edge_speed(chrome) == Point::default() {
        handles.scroll.take();
        return;
    }
    if handles.scroll.borrow().is_some() {
        return;
    }
    handles.scrolled.set(Some(timer::now()));
    let weak = Rc::downgrade(chrome);
    *handles.scroll.borrow_mut() = Some(timer::every(Duration::ZERO, move || {
        let Some(chrome) = weak.upgrade() else {
            return;
        };
        let now = timer::now();
        let since = chrome.handles.scrolled.replace(Some(now)).unwrap_or(now);
        let elapsed = now.saturating_duration_since(since).as_secs_f32();
        let speed = edge_speed(&chrome);
        if speed == Point::default() {
            chrome.handles.scroll.take();
            return;
        }
        let step = Point {
            x: speed.x * elapsed,
            y: speed.y * elapsed,
        };
        if handle_wheel(&chrome, step) == Handled::Yes {
            let rests = &chrome.handles.rests;
            rests.moved(rests.at.get());
            extend(&chrome);
        }
    }));
}

/// Returns how fast the text scrolls under the drag, in logical pixels per
/// second. A drag that began near an edge scrolls towards it only once the
/// finger moved that way. The text a finger drags lies above it, so the text
/// also goes up while the finger itself is at the bottom of the window.
fn edge_speed(chrome: &InputChrome) -> Point {
    let area = chrome.inside();
    let room = scroll_room(chrome);
    let handles = &chrome.handles;
    let (at, from, lift) = (handles.at.get(), handles.from.get(), handles.lift.get());
    let speed = |(low, high): (f32, f32), went: f32, (start, end): (f32, f32), room: (f32, f32)| {
        let zone = EDGE.min((end - start) * 0.25);
        let before = (low - start - zone).max(went + SLOP);
        let after = (high - end + zone).min(went - SLOP);
        let past = if room.0 < 0.0 && before < 0.0 {
            before
        } else if room.1 > 0.0 && after > 0.0 {
            after
        } else {
            0.0
        };
        past.clamp(-REACH, REACH) * RATE
    };
    let (x, y) = (at.x + lift.x, at.y + lift.y);
    let bottom = area.y1 - handles.view.get().1.y1;
    Point {
        x: speed(
            (at.x.min(x), at.x.max(x)),
            at.x - from.x,
            (area.x0, area.x1),
            (room.x0, room.x1),
        ),
        y: speed(
            (y, y.max(at.y + bottom)),
            at.y - from.y,
            (area.y0, area.y1),
            (room.y0, room.y1),
        ),
    }
}

/// Returns the point of the text under `position`. In a one-line field that is
/// a point of the line, however high the field is.
fn text_point(chrome: &InputChrome, position: Point) -> (f32, f32) {
    let (x, y) = layout_position(chrome, position);
    if chrome.scrolls_vertically {
        return (x, y);
    }
    let line = chrome.editor.focus_box();
    (x, (line.y0 + line.y1) * 0.5)
}
