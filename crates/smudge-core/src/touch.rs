//! Fingers on a touch screen: presses that wait, scrolling, flings, long
//! presses and two-finger gestures, and which pointer drives the press.
//!
//! A finger presses through the same routing as the primary mouse button,
//! with hover left out. Over content that can scroll the press waits, since
//! the finger may be about to scroll. The finger that scrolls writes steps
//! into the node's [`on_pan`](crate::element::Element::on_pan) handlers, and
//! once it is lifted a [`Fling`] writes the rest from the app's clock, so
//! the path depends on the time alone and not on how many frames show it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use web_time::Instant;

use crate::editor::EditorOrigin;
use crate::geometry::{Point, Rect};
use crate::input::{
    GestureEvent, GesturePhase, Pointer, PointerButton, PointerId, PointerKind, TouchSelection,
};
use crate::window::{self, Haptic};

use super::interaction::{Handlers, Interaction, past_slop};
use super::{PointerPresence, WidgetId, WidgetTree};

/// How far a finger moves before it stops being a tap, in logical pixels.
pub(super) const SLOP: f32 = 8.0;

/// How long a waiting press rests before the node under it looks pressed.
const SHOW_AFTER: Duration = Duration::from_millis(100);

/// How long a finger rests before it is a long press, unless the app was told
/// another time.
const LONG_PRESS: Duration = Duration::from_millis(500);

/// How long a node looks pressed after a tap too short to show it.
const FLASH: Duration = Duration::from_millis(64);

/// How much of a finger's latest path decides the speed it leaves with.
const SPEED_WINDOW: Duration = Duration::from_millis(100);

/// How long a finger reports nothing before it counts as standing still,
/// unless its reports come further apart than that.
const STANDSTILL: Duration = Duration::from_millis(40);

/// The shortest stretch of a finger's latest path that tells its speed.
const LATEST: Duration = Duration::from_millis(16);

/// How close together reports without a time of their own count as one, for up
/// to [`LATEST`]. A busy app hears several at once, long after the finger was
/// there, and only the last of them says where it is now.
const TOGETHER: Duration = Duration::from_millis(4);

/// The slowest speed that keeps the content moving, in logical pixels per
/// second.
const MIN_FLING: f32 = 50.0;

/// The fastest speed a fling starts with, in logical pixels per second.
const MAX_FLING: f32 = 8000.0;

/// How sharply a fling slows down: the exponent of its remaining distance.
const FLING_DECAY: f32 = 2.358_2;

/// How long a fling that starts with [`FLING_SPEED`] lasts, in seconds.
const FLING_TIME: f32 = 0.825_4;

/// The speed [`FLING_TIME`] belongs to, in logical pixels per second.
const FLING_SPEED: f32 = 2223.9;

/// How long after a tap a second one still makes a double tap.
const DOUBLE_TAP: Duration = Duration::from_millis(300);

/// How far from a tap a second one still makes a double tap, in logical
/// pixels. Two taps of one finger land much further apart than two clicks.
const DOUBLE_TAP_REACH: f32 = 100.0;

/// What a finger is doing.
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    /// It has not moved far enough to scroll, and its press may still wait.
    Waiting,
    /// It holds the press.
    Pressing,
    /// It scrolls the node.
    Panning(WidgetId),
    /// It rests on the node while another finger scrolls it.
    Resting(WidgetId),
    /// It is one of the two fingers of a gesture.
    Gesture,
    /// What it did is over, and it waits to be lifted.
    Idle,
}

/// What a press at a place reaches: the root there, the node that takes the
/// press, and the nearest ones that take the button, a drag, and a long
/// press or a context menu.
type Reach = [Option<WidgetId>; 5];

/// One finger on the screen.
struct Contact {
    /// The finger as it last reported.
    pointer: Pointer,
    /// The finger as it came down, which the press under it hears.
    down: Pointer,
    hold: Hold,
    /// The nodes under the finger when it came down, deepest first.
    chain: Vec<WidgetId>,
    /// What a press reached when the finger came down.
    reach: Reach,
    /// The focus trap that was active when the finger came down.
    trap: Option<WidgetId>,
    start: Point,
    /// When the finger came down, on the app's clock.
    began: Instant,
    at: Point,
    /// The latest part of the path, oldest first, on the finger's own clock
    /// when it has one and on the app's otherwise.
    path: Vec<(Point, Instant)>,
    /// When the first of the reports came that the end of the path stands for.
    joined: Instant,
    /// Whether the times of the path are the finger's own.
    timed: bool,
    /// Whether the finger may still press what it came down on.
    presses: bool,
    /// Whether the finger has moved too far to be a tap.
    strayed: bool,
    /// Whether the finger has rested where it came down so far.
    rests: bool,
    /// The node the waiting press shows as pressed, once it was looked up.
    shown: Option<Option<WidgetId>>,
    /// Whether lifting the finger opens the context menu.
    menu: bool,
}

impl Contact {
    /// Records that the finger is at its place at `now`.
    fn sample(&mut self, now: Instant) {
        let timed = self.pointer.time.is_some();
        let time = self.pointer.time.unwrap_or(now);
        if timed != self.timed {
            self.timed = timed;
            self.path.clear();
        }
        if let Some((last, at)) = self.path.last_mut() {
            let gap = time.saturating_duration_since(*at);
            let since = time.saturating_duration_since(self.joined);
            if gap.is_zero() || (!timed && gap < TOGETHER && since < LATEST) {
                *last = self.at;
                *at = time.max(*at);
                return;
            }
        }
        let stale = self
            .path
            .iter()
            .rposition(|(_, at)| time.saturating_duration_since(*at) > SPEED_WINDOW);
        if let Some(last) = stale {
            self.path.drain(..last);
        }
        self.path.push((self.at, time));
        self.joined = time;
    }

    /// Returns how fast the finger moves when it is lifted at `now`, in
    /// logical pixels per second.
    ///
    /// The fit over the latest path is exact for a steady or a slowing
    /// finger, but overshoots when the finger has just sped up, so it never
    /// exceeds the average speed over the very end of the path. What came
    /// before a pause would slow a flick after it, so the path since the pause
    /// counts alone when that is faster.
    fn velocity(&self, now: Instant) -> Point {
        let [.., (_, before), (last, newest)] = self.path[..] else {
            return Point::default();
        };
        let lifted = self.pointer.time.unwrap_or(now);
        let still = STANDSTILL.max(newest.duration_since(before));
        if self.timed != self.pointer.time.is_some()
            || lifted.saturating_duration_since(newest) > still
        {
            return Point::default();
        }
        let &(from, since) = self
            .path
            .iter()
            .rfind(|(_, at)| newest.duration_since(*at) >= LATEST)
            .unwrap_or(&self.path[0]);
        let lately = newest.duration_since(since).as_secs_f32();
        let resumed = self
            .path
            .windows(2)
            .rposition(|pair| pair[1].1.duration_since(pair[0].1) > STANDSTILL)
            .map(|at| &self.path[at + 1..])
            .filter(|path| newest.duration_since(path[0].1) >= LATEST);
        let speed = |coordinate: fn(Point) -> f32| {
            let latest = (coordinate(last) - coordinate(from)) / lately;
            let over = |path: &[(Point, Instant)]| {
                let fit = slope(path.iter().map(|&(position, at)| {
                    (
                        -newest.duration_since(at).as_secs_f64(),
                        f64::from(coordinate(position)),
                    )
                })) as f32;
                if fit * latest > 0.0 && fit.abs() < latest.abs() {
                    fit
                } else {
                    latest
                }
            };
            let whole = over(&self.path);
            match resumed.map(over) {
                Some(since) if since.abs() > whole.abs() => since,
                _ => whole,
            }
        };
        Point {
            x: speed(|point| point.x),
            y: speed(|point| point.y),
        }
    }

    /// Returns when the finger, if it keeps resting, is due for a change.
    fn deadline(&self, long_press: Duration) -> Option<Instant> {
        let after = if self.hold == Hold::Waiting && self.shown.is_none() {
            SHOW_AFTER.min(long_press)
        } else {
            long_press
        };
        self.began.checked_add(after).filter(|_| self.rests)
    }
}

/// Returns the slope at time zero of the parabola that fits `samples` of a
/// time and a value best, or of the line when they do not fix a parabola.
fn slope(samples: impl Iterator<Item = (f64, f64)>) -> f64 {
    let mut count = 0.0;
    let (mut t1, mut t2, mut t3, mut t4) = (0.0, 0.0, 0.0, 0.0);
    let (mut x0, mut x1, mut x2) = (0.0, 0.0, 0.0);
    for (t, x) in samples {
        count += 1.0;
        t1 += t;
        t2 += t * t;
        t3 += t * t * t;
        t4 += t * t * t * t;
        x0 += x;
        x1 += t * x;
        x2 += t * t * x;
    }
    let line = t2 - t1 * t1 / count;
    let bend = t3 - t1 * t2 / count;
    let curve = t4 - t2 * t2 / count;
    let rise = x1 - t1 * x0 / count;
    let turn = x2 - t2 * x0 / count;
    let fit = line * curve - bend * bend;
    if count > 2.0 && fit > line * curve * 1e-9 {
        (rise * curve - turn * bend) / fit
    } else if line > 0.0 {
        rise / line
    } else {
        0.0
    }
}

/// The scroll a lifted finger leaves behind, which slows to a stop.
struct Fling {
    node: WidgetId,
    start: Instant,
    /// The direction the node scrolls in, one logical pixel long.
    way: Point,
    /// How long it lasts, in seconds.
    lasts: f32,
    /// How far it goes in all.
    reach: f32,
    /// How far it has gone.
    gone: f32,
    /// Whether no frame has moved it yet.
    fresh: bool,
    /// The room of the node when the fling last looked.
    room: Rect,
}

/// The fingers on the screen, what they do, and the pointer that drives the
/// press.
#[derive(Default)]
pub(crate) struct Touch {
    contacts: Vec<Contact>,
    flings: Vec<Fling>,
    /// The node that hears the gesture of two fingers.
    gesture: Option<WidgetId>,
    /// The node that hears the gesture of a touchpad.
    touchpad: Option<WidgetId>,
    /// The pointer that holds the primary press, over a node or not.
    presser: Option<PointerId>,
    /// The pointer the hover follows, or none before the first.
    hoverer: Option<PointerId>,
    /// Whether a finger holds the press.
    pressing: bool,
    /// Whether the pointer whose input runs now is a finger, or none between
    /// two of them.
    asks: Cell<Option<bool>>,
    /// Whether the finger moved or rested too long for its press to click.
    spent: bool,
    /// Where the pointer was before the finger pressed.
    before: Point,
    /// Where the mouse went while another pointer holds the primary press, which
    /// keeps the place of the pointer. The wheel turns there.
    aside: Option<Point>,
    /// The node that looks pressed after a short tap, and until when.
    flash: Option<(WidgetId, Instant)>,
    /// Whether a finger that scrolled was lifted since anybody asked.
    panned: bool,
    /// How long a long press takes, or none for [`LONG_PRESS`].
    long_press: Option<Duration>,
    /// The node that keeps drags after a long press and was just tapped,
    /// where, and when the finger was lifted.
    tap: Option<(WidgetId, Point, Instant)>,
}

impl Touch {
    /// Creates the state of a tree without fingers, whose long press takes as
    /// long as here.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn beside(&self) -> Touch {
        Touch {
            long_press: self.long_press,
            ..Touch::default()
        }
    }

    fn long_press(&self) -> Duration {
        self.long_press.unwrap_or(LONG_PRESS)
    }

    pub(super) fn pressing(&self) -> bool {
        self.pressing
    }

    /// Returns whether a hit test is for a finger: for the pointer whose input
    /// runs now, and otherwise for the one that has its place in the tree.
    pub(super) fn by_finger(&self) -> bool {
        self.asks.get().unwrap_or(self.pressing)
    }

    /// Returns whether the release of the held press is no click.
    pub(super) fn spent(&self) -> bool {
        self.spent
    }

    /// Returns where the finger that holds the press came down. A finger
    /// trembles, so its release counts there too, not only where it lifts.
    pub(super) fn pressed_at(&self) -> Option<Point> {
        let mut contacts = self.contacts.iter().filter(|_| self.pressing);
        let contact = contacts.find(|contact| contact.hold == Hold::Pressing)?;
        Some(contact.start)
    }

    /// Returns the pointer that holds the primary press.
    pub(super) fn presser(&self) -> Option<PointerId> {
        self.presser
    }

    pub(super) fn set_presser(&mut self, presser: Option<PointerId>) {
        self.presser = presser;
    }

    /// Returns whether another pointer than `id` holds the primary press.
    pub(super) fn held_by_another(&self, id: PointerId) -> bool {
        self.presser.is_some_and(|presser| presser != id)
    }

    /// Returns where the mouse is while that is another place than the
    /// pointer's.
    pub(super) fn aside(&self) -> Option<Point> {
        self.aside
    }

    /// Returns whether a finger is on the screen.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn has_contacts(&self) -> bool {
        !self.contacts.is_empty()
    }

    fn find(&self, pointer: Pointer) -> Option<usize> {
        self.contacts
            .iter()
            .position(|contact| contact.pointer.id == pointer.id)
    }
}

/// Returns whether a node with `room` can scroll at all.
fn scrolls(room: Rect) -> bool {
    room.x0 < 0.0 || room.x1 > 0.0 || room.y0 < 0.0 || room.y1 > 0.0
}

/// Returns whether both ends of a room moved between `last` and `now`, which
/// a scroll does and content that grows or shrinks at one end does not.
fn shifted(last: (f32, f32), now: (f32, f32)) -> bool {
    (last.0 - now.0).abs() > 0.5 && (last.1 - now.1).abs() > 0.5
}

/// Returns whether no scrolling takes a finger's drag from the node.
fn keeps_drag(handlers: &Handlers) -> bool {
    handlers
        .watchers
        .as_ref()
        .is_some_and(|watchers| watchers.keep_pointer_drag && watchers.long_press.is_none())
}

/// Returns whether a drag belongs to the node after a long press, as one that
/// extends a selection does.
pub(super) fn drags_after_long_press(handlers: &Handlers) -> bool {
    handlers
        .watchers
        .as_ref()
        .is_some_and(|watchers| watchers.keep_pointer_drag && watchers.long_press.is_some())
}

/// Returns the selection over the texts in the node.
pub(super) fn touch_selection(handlers: &Handlers) -> Option<&Rc<dyn TouchSelection>> {
    handlers.watchers.as_ref()?.touch_selection.as_ref()
}

/// Returns whether the node is a text of a selection.
fn is_selectable(handlers: &Handlers) -> bool {
    handlers
        .drag_over
        .as_ref()
        .is_some_and(|over| over.origin.is_some())
}

/// Returns whether the node itself hears a long press.
fn hears_long_press(handlers: &Handlers) -> bool {
    handlers
        .watchers
        .as_ref()
        .is_some_and(|watchers| watchers.long_press.is_some())
}

/// Returns whether the node follows a drag from its first move.
fn observes_drag(handlers: &Handlers) -> bool {
    handlers.on_drag.is_some()
        && !drags_after_long_press(handlers)
        && handlers
            .watchers
            .as_ref()
            .is_none_or(|watchers| watchers.drag_claim.is_none())
}

/// Returns whether a finger that rested may drag on the node.
fn lifts(handlers: &Handlers) -> bool {
    handlers.on_drag.is_some()
        || handlers.on_button_down.is_some()
        || keeps_drag(handlers)
        || is_source(handlers)
}

/// Returns whether the node can be picked up and dropped elsewhere.
pub(super) fn is_source(handlers: &Handlers) -> bool {
    handlers
        .dnd
        .as_ref()
        .is_some_and(|dnd| dnd.source.is_some())
}

impl WidgetTree {
    /// Makes every hit test one for a finger or for another pointer, until the
    /// next call. `None` leaves it to the pointer that has its place in the
    /// tree.
    pub(crate) fn ask_by_finger(&self, finger: Option<bool>) {
        self.touch.asks.set(finger);
    }

    /// Routes a move of `pointer`.
    ///
    /// While a pointer holds a press, a move of another one reaches only the
    /// buttons that one holds. `now` is there for a finger.
    pub(crate) fn input_moved(&mut self, pointer: Pointer, position: Point, now: Option<Instant>) {
        if let Some(now) = now {
            if let Some(at) = self.touch.find(pointer) {
                self.contact_moved(at, pointer, position, Some(now));
            }
        } else if self.touch.held_by_another(pointer.id) {
            if self.touch.pressing {
                self.touch.before = position;
            }
            if pointer.kind == PointerKind::Mouse {
                self.touch.aside = Some(position);
            }
            self.run_button_moves(pointer, position);
        } else {
            self.touch.hoverer = Some(pointer.id);
            self.touch.aside = None;
            self.pointer_move(pointer, position);
        }
    }

    /// Routes a press of `pointer`. A press of the mouse or a pen ends the
    /// one a finger holds, and a finger that waits no longer presses. `now` is
    /// there for a finger.
    pub(crate) fn input_down(
        &mut self,
        pointer: Pointer,
        position: Point,
        button: PointerButton,
        now: Option<Instant>,
    ) {
        if let Some(now) = now {
            self.contact_down(pointer, position, now, !pointer.on_touchpad);
            return;
        }
        for at in 0..self.touch.contacts.len() {
            match self.touch.contacts[at].hold {
                Hold::Pressing => self.quit(at, GesturePhase::Cancelled),
                Hold::Waiting => self.end_tap(at),
                _ => {}
            }
        }
        self.end_flash();
        if !self.touch.flings.is_empty() {
            self.catch_fling(self.hit_any(position, false));
        }
        if button == PointerButton::Primary || !self.touch.held_by_another(pointer.id) {
            self.touch.hoverer = Some(pointer.id);
            if pointer.kind == PointerKind::Mouse {
                self.touch.aside = None;
            }
        }
        self.pointer_down(pointer, position, button);
    }

    /// Routes a release of `pointer`. `now` is there for a finger.
    pub(crate) fn input_up(
        &mut self,
        pointer: Pointer,
        position: Point,
        button: PointerButton,
        now: Option<Instant>,
    ) {
        if let Some(now) = now {
            self.contact_up(pointer, position, now);
        } else if self.touch.held_by_another(pointer.id) {
            self.run_button_up(pointer, button, position);
        } else {
            self.pointer_up(pointer, position, button);
        }
    }

    /// Routes `pointer` leaving the window, which a finger never does.
    pub(crate) fn input_left(&mut self, pointer: Pointer) {
        if pointer.kind != PointerKind::Touch
            && !self.touch.pressing
            && self.touch.hoverer.is_none_or(|id| id == pointer.id)
        {
            self.pointer_left();
        }
    }

    /// Ends everything `pointer` holds without a release.
    pub(crate) fn input_cancelled(&mut self, pointer: Pointer) {
        if pointer.kind != PointerKind::Touch {
            self.end_press(Some(pointer.id));
        } else if let Some(at) = self.touch.find(pointer) {
            self.quit(at, GesturePhase::Cancelled);
            self.touch.contacts.remove(at);
        }
    }

    /// Lets a finger in that went down in another view at `position`. It
    /// scrolls and joins a gesture like any other, but presses nothing. A pen
    /// does none of that, and never comes up as a finger does.
    pub(crate) fn contact_handed_over(&mut self, pointer: Pointer, position: Point, now: Instant) {
        if pointer.kind == PointerKind::Touch {
            self.contact_down(pointer, position, now, false);
        }
    }

    /// Returns what a press at `position`, whose nodes are `chain`, reaches.
    fn reach(&self, chain: &[WidgetId], position: Point) -> Reach {
        let nearest = |takes: fn(&Handlers) -> bool| {
            chain
                .iter()
                .copied()
                .find(|&id| self.enabled_hit(id) && takes(&self.nodes[id].handlers))
        };
        [
            chain.last().copied(),
            self.target(position),
            nearest(|handlers| handlers.on_button_down.is_some()),
            nearest(|handlers| handlers.on_drag.is_some()),
            chain.iter().copied().find(|&id| {
                let handlers = &self.nodes[id].handlers;
                self.enabled_hit(id)
                    && (handlers.on_context_menu.is_some()
                        || hears_long_press(handlers)
                        || self.selects(chain, id))
            }),
        ]
    }

    /// Returns whether a long press on `chain` selects for the node `id`, as
    /// it does on a text of its selection, unless that node or one between the
    /// two can be dragged and waits for it.
    fn selects(&self, chain: &[WidgetId], id: WidgetId) -> bool {
        let has = |id: WidgetId, what: fn(&Handlers) -> bool| {
            self.nodes.get(id).is_some_and(|node| what(&node.handlers))
        };
        let source = |id: WidgetId| self.enabled_hit(id) && has(id, is_source);
        let mut below = chain.iter().copied().take_while(|&below| below != id);
        has(id, |handlers| touch_selection(handlers).is_some())
            && !has(id, hears_long_press)
            && !source(id)
            && below.clone().any(|below| has(below, is_selectable))
            && !below.any(source)
    }

    /// Returns whether a press of the finger at `at` still reaches what the
    /// finger came down on.
    fn lands(&self, at: usize) -> bool {
        let contact = &self.touch.contacts[at];
        !self.covered(contact)
            && self.reach(
                &self.chain(self.hit_any(contact.start, false)),
                contact.start,
            ) == contact.reach
    }

    /// Returns whether a focus trap, such as a modal dialog, opened over the
    /// finger since it came down.
    fn covered(&self, contact: &Contact) -> bool {
        self.active_focus_trap().is_some_and(|trap| {
            Some(trap) != contact.trap && !contact.chain.iter().any(|&id| self.is_within(id, trap))
        })
    }

    fn contact_down(&mut self, pointer: Pointer, position: Point, now: Instant, presses: bool) {
        self.input_cancelled(pointer);
        let presses = presses
            && self.touch.presser.is_none()
            && self
                .touch
                .contacts
                .iter()
                .all(|contact| contact.hold == Hold::Idle);
        let chain = self.chain(self.hit_any(position, false));
        let origin = chain.first().copied();
        let hold = self
            .catch_fling(origin)
            .map_or(Hold::Waiting, Hold::Panning);
        let new = self.touch.contacts.len();
        let time = pointer.time.unwrap_or(now);
        let reach = self.reach(&chain, position);
        let again = self.touch.tap.take().is_some_and(|(id, place, lifted)| {
            reach[4] == Some(id)
                && time.saturating_duration_since(lifted) <= DOUBLE_TAP
                && !past_slop(place, position, DOUBLE_TAP_REACH)
        });
        self.touch.contacts.push(Contact {
            pointer,
            down: pointer,
            hold,
            reach,
            chain,
            trap: self.active_focus_trap(),
            start: position,
            began: now,
            at: position,
            path: vec![(position, time)],
            joined: time,
            timed: pointer.time.is_some(),
            presses: false,
            strayed: false,
            rests: false,
            shown: None,
            menu: false,
        });
        if self.touch.gesture.is_some() {
            self.touch.contacts[new].hold = Hold::Idle;
            return;
        }
        for old in 0..new {
            let [old_contact, new_contact] = [old, new].map(|at| &self.touch.contacts[at]);
            if old_contact.hold == Hold::Idle {
                continue;
            }
            let shared = self.gesture_target(&new_contact.chain, Some(&old_contact.chain));
            let panned = match old_contact.hold {
                Hold::Panning(node) if new_contact.chain.contains(&node) => Some(node),
                _ => None,
            };
            if let Some(node) = shared {
                for at in [old, new] {
                    self.quit(at, GesturePhase::Ended);
                    self.touch.contacts[at].hold = Hold::Gesture;
                }
                self.touch.gesture = Some(node);
                let first = self.touch.contacts[old].at;
                self.report_gesture(GesturePhase::Started, first, first, old);
                return;
            }
            if let Some(node) = panned {
                self.touch.contacts[old].hold = Hold::Resting(node);
                self.touch.contacts[new].hold = Hold::Panning(node);
            }
        }
        if presses && self.touch.contacts[new].hold == Hold::Waiting {
            let contact = &mut self.touch.contacts[new];
            contact.presses = true;
            contact.rests = !again;
            if again {
                self.long_press(new, false);
            }
            if self.touch.contacts[new].hold == Hold::Waiting
                && self.pan_target(new, &|_, room| scrolls(room)).is_none()
            {
                self.press_contact(new);
            }
        }
    }

    /// Follows the finger at `at` to `position`. The place it is lifted at
    /// comes without a time, because it tells nothing about its speed.
    fn contact_moved(
        &mut self,
        at: usize,
        pointer: Pointer,
        position: Point,
        moved: Option<Instant>,
    ) {
        let contact = &mut self.touch.contacts[at];
        let before = std::mem::replace(&mut contact.at, position);
        contact.pointer = pointer;
        if let Some(now) = moved {
            contact.sample(now);
        }
        if !contact.strayed && past_slop(contact.start, position, SLOP) {
            contact.strayed = true;
            contact.rests = false;
            contact.menu = false;
            if contact.hold == Hold::Pressing {
                self.touch.spent = true;
            }
            self.hide_waiting(at);
        }
        match self.touch.contacts[at].hold {
            Hold::Waiting => self.leave_slop(at, before),
            Hold::Pressing => self.pointer_move(pointer, position),
            Hold::Panning(node) => self.pan(node, self.step_between(node, position, before)),
            Hold::Gesture
                if self
                    .touch
                    .gesture
                    .is_some_and(|node| self.can_receive_input(node)) =>
            {
                self.report_gesture(GesturePhase::Changed, before, position, at);
            }
            Hold::Gesture => self.quit(at, GesturePhase::Cancelled),
            Hold::Resting(_) | Hold::Idle => {}
        }
    }

    fn contact_up(&mut self, pointer: Pointer, position: Point, now: Instant) {
        let Some(at) = self.touch.find(pointer) else {
            return;
        };
        if self.touch.contacts[at].at != position {
            self.contact_moved(at, pointer, position, None);
        }
        let contact = &mut self.touch.contacts[at];
        contact.pointer = pointer;
        let start = contact.start;
        let velocity = contact.velocity(now);
        let (menu, taps) = (contact.menu, contact.presses && !contact.strayed);
        let hold = contact.hold;
        let time = pointer.time.unwrap_or(now);
        let tapped =
            contact.reach[4].filter(|_| taps && !(hold == Hold::Pressing && self.touch.spent));
        self.touch.tap = tapped
            .filter(|&id| {
                self.nodes.get(id).is_some_and(|node| {
                    let contact = &self.touch.contacts[at];
                    let presses = contact.reach[1].is_some_and(|target| target != id);
                    drags_after_long_press(&node.handlers)
                        || (!presses && self.selects(&contact.chain, id))
                })
            })
            .map(|id| (id, start, time));
        let selection = self.touch.contacts[at]
            .chain
            .iter()
            .copied()
            .find(|&id| {
                self.nodes
                    .get(id)
                    .is_some_and(|node| touch_selection(&node.handlers).is_some())
            })
            .filter(|_| {
                taps && match hold {
                    Hold::Waiting => self.lands(at),
                    Hold::Pressing => !self.touch.spent,
                    _ => false,
                }
            });
        match hold {
            Hold::Waiting if taps && self.lands(at) => {
                let unseen = self.touch.contacts[at].shown.flatten().is_none();
                self.press_contact(at);
                let pressed = self.pressed;
                self.lift_press(pointer, position);
                if let Some(id) = pressed.filter(|_| unseen) {
                    self.set_bit(id, Interaction::PRESSED, true);
                    self.touch.flash = Some((id, now + FLASH));
                }
            }
            Hold::Pressing if menu => {
                self.quit(at, GesturePhase::Ended);
                if self.lands(at) {
                    self.open_menu(at, start);
                }
            }
            Hold::Pressing => self.lift_press(pointer, position),
            Hold::Panning(node) => {
                self.quit(at, GesturePhase::Ended);
                let scrolled = self
                    .touch
                    .contacts
                    .iter()
                    .any(|contact| contact.hold == Hold::Panning(node));
                if !scrolled {
                    self.fling(node, velocity, now);
                }
            }
            _ => self.quit(at, GesturePhase::Ended),
        }
        self.touch.contacts.remove(at);
        if let Some(node) = selection.and_then(|id| self.nodes.get(id))
            && let Some(selection) = touch_selection(&node.handlers)
        {
            node.owner.with(|| selection.end(true));
        }
    }

    /// Ends what the finger at `at` does without pressing or flinging
    /// anything, and leaves it idle.
    fn quit(&mut self, at: usize, phase: GesturePhase) {
        self.end_tap(at);
        let contact = &mut self.touch.contacts[at];
        match std::mem::replace(&mut contact.hold, Hold::Idle) {
            Hold::Pressing => {
                let id = contact.pointer.id;
                self.end_press(Some(id));
                self.leave_press();
            }
            Hold::Panning(node) => {
                self.touch.panned = true;
                let next = self
                    .touch
                    .contacts
                    .iter_mut()
                    .rfind(|contact| contact.hold == Hold::Resting(node));
                if let Some(next) = next {
                    next.hold = Hold::Panning(node);
                }
            }
            Hold::Gesture => {
                let position = self.touch.contacts[at].at;
                self.report_gesture(phase, position, position, at);
                self.touch.gesture = None;
                let other = self
                    .touch
                    .contacts
                    .iter_mut()
                    .find(|contact| contact.hold == Hold::Gesture);
                if let Some(other) = other {
                    other.hold = Hold::Waiting;
                    other.start = other.at;
                }
            }
            Hold::Waiting | Hold::Resting(_) | Hold::Idle => {}
        }
    }

    /// Lets the finger at `at` press nothing any more. It may still scroll.
    fn end_tap(&mut self, at: usize) {
        self.hide_waiting(at);
        let contact = &mut self.touch.contacts[at];
        contact.presses = false;
        contact.rests = false;
        contact.menu = false;
    }

    /// Lets go of every finger, as when the window loses the input focus.
    pub(super) fn drop_contacts(&mut self) {
        for at in 0..self.touch.contacts.len() {
            self.quit(at, GesturePhase::Cancelled);
        }
        self.touch.contacts.clear();
    }

    /// Presses at the place the finger came down.
    fn press_contact(&mut self, at: usize) {
        self.hide_waiting(at);
        self.end_flash();
        let contact = &mut self.touch.contacts[at];
        contact.hold = Hold::Pressing;
        let (down, start, spent) = (contact.down, contact.start, contact.strayed);
        if self.pointer_inside() {
            self.pointer_left();
        }
        self.touch.before = self.pointer;
        self.touch.pressing = true;
        self.touch.spent = spent;
        self.pointer_down(down, start, PointerButton::Primary);
    }

    fn lift_press(&mut self, pointer: Pointer, position: Point) {
        self.pointer_up(pointer, position, PointerButton::Primary);
        self.leave_press();
    }

    /// Puts the pointer back where it was before the finger pressed, outside
    /// the window until the mouse moves again.
    fn leave_press(&mut self) {
        self.touch.pressing = false;
        self.touch.spent = false;
        self.pointer = self.touch.before;
        self.pointer_presence = PointerPresence::Outside;
    }

    fn hide_waiting(&mut self, at: usize) {
        if let Some(Some(id)) = self.touch.contacts[at].shown.take() {
            self.set_bit(id, Interaction::PRESSED, false);
        }
    }

    fn end_flash(&mut self) {
        if let Some((id, _)) = self.touch.flash.take() {
            self.set_bit(id, Interaction::PRESSED, false);
        }
    }

    pub(crate) fn set_long_press_time(&mut self, time: Duration) {
        self.touch.long_press = Some(time);
    }

    /// Returns when a resting finger or a flash is due.
    pub(crate) fn touch_deadline(&self) -> Option<Instant> {
        let long_press = self.touch.long_press();
        self.touch
            .contacts
            .iter()
            .filter_map(|contact| contact.deadline(long_press))
            .chain(self.touch.flash.map(|(_, until)| until))
            .min()
    }

    /// Shows a waiting press, starts a long press and ends a flash when each
    /// is due.
    pub(crate) fn run_touch_deadlines(&mut self, now: Instant) {
        self.ask_by_finger(Some(true));
        if self.touch.flash.is_some_and(|(_, until)| now >= until) {
            self.end_flash();
        }
        for at in 0..self.touch.contacts.len() {
            let contact = &self.touch.contacts[at];
            if !contact.rests {
                continue;
            }
            if contact.hold == Hold::Waiting
                && contact.shown.is_none()
                && now >= contact.began + SHOW_AFTER
            {
                let target = contact.reach[1];
                if !self.lands(at) {
                    self.end_tap(at);
                    continue;
                }
                self.touch.contacts[at].shown = Some(target);
                if let Some(id) = target {
                    self.set_bit(id, Interaction::PRESSED, true);
                }
            }
            let began = self.touch.contacts[at].began;
            if now.saturating_duration_since(began) >= self.touch.long_press() {
                self.touch.contacts[at].rests = false;
                let _origin = self.editor_origin(EditorOrigin::User);
                self.long_press(at, true);
            }
        }
        self.ask_by_finger(None);
    }

    /// Hands the resting finger at `at` to the nearest node that asks for a
    /// long press or a context menu, or starts the press of a node that can
    /// be dragged. A node with a context menu that can be dragged is pressed
    /// first, and the menu waits until the finger is lifted without a drag.
    ///
    /// The finger feels it once something takes it, unless it is the second tap
    /// of a double tap and has not `rested`.
    fn long_press(&mut self, at: usize, rested: bool) {
        if !self.lands(at) {
            self.end_tap(at);
            return;
        }
        let contact = &self.touch.contacts[at];
        let position = contact.at;
        let waiting = contact.hold == Hold::Waiting;
        let [.., held] = contact.reach;
        let Some(id) = held else {
            if waiting && self.drags(at, lifts) {
                self.press_contact(at);
            }
            self.press_source_of_text(at);
            return;
        };
        let heard = hears_long_press(&self.nodes[id].handlers);
        let selects = self.selects(&contact.chain, id);
        let menu = !(heard || selects)
            && contact
                .chain
                .iter()
                .take_while(|&&below| self.is_within(below, id))
                .any(|&below| self.enabled_hit(below) && is_source(&self.nodes[below].handlers));
        if !heard && !selects && !menu {
            self.quit(at, GesturePhase::Ended);
            self.open_menu(at, position);
            return;
        }
        if selects && !self.select_word(at, id) {
            return;
        }
        if waiting {
            self.press_contact(at);
        }
        if menu {
            self.press_source_of_text(at);
        }
        self.touch.spent = true;
        self.touch.contacts[at].menu = menu;
        let local = self.local_position(id, position);
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        if rested && !menu {
            owner.with(|| window::haptic(Haptic::LongPress));
        }
        if selects {
            self.claim_press(id, position);
        }
        if let Some(handler) = self
            .nodes
            .get_mut(id)
            .and_then(|node| node.handlers.watchers.as_mut())
            .and_then(|watchers| watchers.long_press.as_mut())
            .filter(|_| heard)
        {
            owner.with(|| handler(local));
        }
    }

    /// Hands the press on a text of a selection to what can be dragged around
    /// it, so a link there does not open when the finger lifts.
    fn press_source_of_text(&mut self, at: usize) {
        let Some(text) = self.pressed.filter(|&id| {
            self.touch.contacts[at].hold == Hold::Pressing
                && self
                    .nodes
                    .get(id)
                    .is_some_and(|node| is_selectable(&node.handlers) && !lifts(&node.handlers))
        }) else {
            return;
        };
        let contact = &self.touch.contacts[at];
        let around = contact.chain.iter().copied().skip_while(|&id| id != text);
        let source = around
            .filter(|&id| self.enabled_hit(id))
            .find(|&id| lifts(&self.nodes[id].handlers))
            .filter(|&id| is_source(&self.nodes[id].handlers));
        if let Some(source) = source {
            self.press_source(source, contact.start);
        }
    }

    /// Selects the word under the finger at `at` in the selection of `scope`,
    /// and returns whether there is one.
    fn select_word(&mut self, at: usize, scope: WidgetId) -> bool {
        let contact = &self.touch.contacts[at];
        let position = if contact.hold == Hold::Pressing {
            contact.at
        } else {
            contact.start
        };
        let text = self
            .chain(self.hit_any(position, false))
            .into_iter()
            .find(|&id| is_selectable(&self.nodes[id].handlers));
        let Some(text) = text else {
            return false;
        };
        self.run_drag_over(text, self.content_position(text, position));
        self.nodes.get(scope).is_some_and(|node| {
            touch_selection(&node.handlers)
                .is_some_and(|selection| node.owner.with(|| selection.long_press()))
        })
    }

    /// Asks for the context menu of what the finger at `at` came down on, and
    /// lets the finger feel it.
    fn open_menu(&mut self, at: usize, position: Point) {
        let [.., held] = self.touch.contacts[at].reach;
        self.dismiss_outside(position);
        if let Some(owner) = held.and_then(|id| self.owner(id)) {
            owner.with(|| window::haptic(Haptic::LongPress));
        }
        self.run_context_menu(held, position);
    }

    /// Returns whether a node between the one the finger at `at` came down
    /// on and the nearest one that scrolls `wants` the drag itself.
    fn drags(&self, at: usize, wants: fn(&Handlers) -> bool) -> bool {
        self.touch.contacts[at]
            .chain
            .iter()
            .take_while(|&&id| !self.pan_room(id).is_some_and(scrolls))
            .any(|&id| self.can_receive_input(id) && wants(&self.nodes[id].handlers))
    }

    /// Returns how far `id` can scroll under a finger, when it scrolls so.
    fn pan_room(&self, id: WidgetId) -> Option<Rect> {
        let node = self.nodes.get(id)?;
        let pan = node.handlers.watchers.as_ref()?.pan.as_ref()?;
        Some(node.owner.with(|| (pan.room)()))
    }

    /// Returns the deepest node that the finger at `at` came down on, that
    /// is still there and whose room `fits`.
    fn pan_target(&self, at: usize, fits: &dyn Fn(WidgetId, Rect) -> bool) -> Option<WidgetId> {
        let contact = &self.touch.contacts[at];
        if self.covered(contact) {
            return None;
        }
        contact.chain.iter().copied().find(|&id| {
            self.can_receive_input(id) && self.pan_room(id).is_some_and(|room| fits(id, room))
        })
    }

    fn pan(&mut self, id: WidgetId, step: Point) {
        if !self.can_receive_input(id) {
            return;
        }
        let owner = self.nodes[id].owner.clone();
        if let Some(pan) = self.nodes[id]
            .handlers
            .watchers
            .as_mut()
            .and_then(|watchers| watchers.pan.as_mut())
        {
            owner.with(|| (pan.scroll)(step));
        }
    }

    /// Starts to scroll, or to drag what can be dragged, once the waiting
    /// finger at `at` moved far enough from where it came down.
    ///
    /// The axis the finger passed the slop on first decides. The content
    /// starts from the exact place that happened, which lies between two
    /// samples, so its path does not depend on how often the finger reports.
    fn leave_slop(&mut self, at: usize, before: Point) {
        let contact = &self.touch.contacts[at];
        let (presses, pointer) = (contact.presses, contact.pointer);
        let (start, position) = (contact.start, contact.at);
        let passed = |start: f32, before: f32, now: f32| {
            let side = (now - start).signum();
            let (before, now) = ((before - start) * side, (now - start) * side);
            (now > SLOP).then_some(if before < SLOP {
                (SLOP - before) / (now - before)
            } else {
                0.0
            })
        };
        let across = passed(start.x, before.x, position.x);
        let down = passed(start.y, before.y, position.y);
        if across.or(down).is_none() {
            return;
        }
        let presses = presses && self.lands(at);
        if presses && self.drags(at, keeps_drag) {
            self.press_contact(at);
            self.pointer_move(pointer, position);
            return;
        }
        let down_first = down.unwrap_or(f32::MAX) <= across.unwrap_or(f32::MAX);
        for vertical in [down_first, !down_first] {
            let (share, back) = if vertical {
                (down, position.y > start.y)
            } else {
                (across, position.x > start.x)
            };
            let Some(share) = share else {
                continue;
            };
            let side = |id: WidgetId, room: Rect| {
                let (vertical, back) = if self.is_turned(id) {
                    let way = self.step_between(id, start, position);
                    let vertical = way.y.abs() >= way.x.abs();
                    (vertical, if vertical { way.y > 0.0 } else { way.x > 0.0 })
                } else {
                    (vertical, back)
                };
                let (backward, forward) = if vertical {
                    (room.y0 < 0.0, room.y1 > 0.0)
                } else {
                    (room.x0 < 0.0, room.x1 > 0.0)
                };
                (if back { backward } else { forward }, backward || forward)
            };
            let node = self
                .pan_target(at, &|id, room| side(id, room).0)
                .or_else(|| self.pan_target(at, &|id, room| side(id, room).1));
            if let Some(node) = node {
                self.start_pan(at, node);
                let step = self.step_between(node, position, before);
                self.pan(
                    node,
                    Point {
                        x: step.x * (1.0 - share),
                        y: step.y * (1.0 - share),
                    },
                );
                return;
            }
            if presses && self.drags(at, observes_drag) {
                self.press_contact(at);
                self.pointer_move(pointer, position);
                return;
            }
        }
    }

    /// Gives the scrolling of `node` to the finger at `at`, and takes it and
    /// any waiting press from the other fingers on the node.
    fn start_pan(&mut self, at: usize, node: WidgetId) {
        self.stop_fling(node);
        for index in 0..self.touch.contacts.len() {
            let contact = &self.touch.contacts[index];
            let shares = match contact.hold {
                Hold::Waiting => contact.chain.contains(&node),
                Hold::Panning(other) => other == node,
                _ => false,
            };
            if index != at && !shares {
                continue;
            }
            self.end_tap(index);
            self.touch.contacts[index].hold = if index == at {
                Hold::Panning(node)
            } else {
                Hold::Resting(node)
            };
        }
    }

    /// Keeps `node` scrolling after a finger that moved at `velocity` was
    /// lifted at `start`.
    fn fling(&mut self, node: WidgetId, velocity: Point, start: Instant) {
        let Some(room) = self.pan_room(node) else {
            return;
        };
        let velocity = self.step_between(node, Point::default(), velocity);
        let along = |speed: f32, low: f32, high: f32| {
            if low < 0.0 || high > 0.0 { -speed } else { 0.0 }
        };
        let x = along(velocity.x, room.x0, room.x1);
        let y = along(velocity.y, room.y0, room.y1);
        let speed = x.hypot(y);
        if speed.is_nan() || speed < MIN_FLING {
            return;
        }
        let way = Point {
            x: x / speed,
            y: y / speed,
        };
        let speed = speed.min(MAX_FLING);
        let lasts = FLING_TIME * (speed / FLING_SPEED).powf(1.0 / (FLING_DECAY - 1.0));
        self.touch.flings.push(Fling {
            node,
            start,
            way,
            lasts,
            reach: speed * lasts / FLING_DECAY,
            gone: 0.0,
            fresh: true,
            room,
        });
    }

    /// Stops the flings of the nodes around `origin` and returns the deepest
    /// of those nodes.
    pub(super) fn catch_fling(&mut self, origin: Option<WidgetId>) -> Option<WidgetId> {
        let mut caught = None;
        let mut next = origin;
        while !self.touch.flings.is_empty()
            && let Some(id) = next
        {
            next = self.pointer_parent(id);
            if self.stop_fling(id) {
                caught = caught.or(Some(id));
            }
        }
        caught
    }

    /// Stops the fling of `node` and returns whether there was one.
    fn stop_fling(&mut self, node: WidgetId) -> bool {
        let fling = self
            .touch
            .flings
            .iter()
            .position(|fling| fling.node == node);
        if let Some(at) = fling {
            self.touch.flings.remove(at);
        }
        fling.is_some()
    }

    /// Returns whether a finger scrolls something, or did and was lifted since
    /// the last call.
    pub(crate) fn take_panning(&mut self) -> bool {
        let panned = std::mem::take(&mut self.touch.panned);
        let mut contacts = self.touch.contacts.iter();
        panned || contacts.any(|contact| matches!(contact.hold, Hold::Panning(_)))
    }

    /// Returns the nodes that a finger flung and that still scroll.
    pub(super) fn flinging(&self) -> impl Iterator<Item = WidgetId> {
        self.touch.flings.iter().map(|fling| fling.node)
    }

    pub(super) fn is_flinging(&self) -> bool {
        !self.touch.flings.is_empty()
    }

    /// Returns whether a finger scrolls something around `id`, or its fling
    /// still does.
    pub(super) fn is_scrolled_by_touch(&self, id: WidgetId) -> bool {
        let panned = self
            .touch
            .contacts
            .iter()
            .filter_map(|contact| match contact.hold {
                Hold::Panning(node) => Some(node),
                _ => None,
            });
        panned
            .chain(self.touch.flings.iter().map(|fling| fling.node))
            .any(|node| self.is_within(id, node))
    }

    pub(super) fn has_fresh_fling(&self) -> bool {
        self.touch.flings.iter().any(|fling| fling.fresh)
    }

    /// Remembers where every fling is once the frame laid the content out, so
    /// the next step can tell whether the app moved it since.
    pub(crate) fn settle_flings(&mut self) {
        for at in 0..self.touch.flings.len() {
            if let Some(room) = self.pan_room(self.touch.flings[at].node) {
                self.touch.flings[at].room = room;
            }
        }
    }

    /// Lets every fling go on at `now` from where it was at `still`.
    pub(crate) fn resume_flings(&mut self, still: Instant, now: Instant) {
        for fling in &mut self.touch.flings {
            let run = still.saturating_duration_since(fling.start);
            fling.start = now.checked_sub(run).unwrap_or(now);
        }
    }

    /// Moves every fling to where it is at `now`, and ends those that ran out
    /// of speed or room and those whose content the app scrolled elsewhere.
    pub(crate) fn step_flings(&mut self, now: Instant) {
        let mut at = 0;
        while let Some(fling) = self.touch.flings.get_mut(at) {
            let share = now.saturating_duration_since(fling.start).as_secs_f32() / fling.lasts;
            let left = (1.0 - share).max(0.0).powf(FLING_DECAY);
            let gone = fling.reach * (1.0 - left);
            let step = gone - std::mem::replace(&mut fling.gone, gone);
            fling.fresh = false;
            let (node, way, last) = (fling.node, fling.way, fling.room);
            let open = |way: f32, low: f32, high: f32| {
                (way < 0.0 && low < 0.0) || (way > 0.0 && high > 0.0)
            };
            let moves = self.can_receive_input(node)
                && self.pan_room(node).is_some_and(|room| {
                    !shifted((last.x0, last.x1), (room.x0, room.x1))
                        && !shifted((last.y0, last.y1), (room.y0, room.y1))
                        && (open(way.x, room.x0, room.x1) || open(way.y, room.y0, room.y1))
                });
            if moves {
                self.pan(
                    node,
                    Point {
                        x: way.x * step,
                        y: way.y * step,
                    },
                );
            }
            if moves && share < 1.0 {
                at += 1;
            } else {
                self.touch.flings.remove(at);
            }
        }
    }

    /// Returns the deepest node of `chain`, and of `other` when there is one,
    /// that hears gestures.
    fn gesture_target(&self, chain: &[WidgetId], other: Option<&[WidgetId]>) -> Option<WidgetId> {
        chain.iter().copied().find(|&id| {
            self.can_receive_input(id)
                && other.is_none_or(|other| other.contains(&id))
                && self.nodes[id]
                    .handlers
                    .watchers
                    .as_ref()
                    .is_some_and(|watchers| watchers.gesture.is_some())
        })
    }

    /// Reports the step of the two-finger gesture in which the finger at
    /// `at` went from `before` to `now`.
    fn report_gesture(&mut self, phase: GesturePhase, before: Point, now: Point, at: usize) {
        let other = self
            .touch
            .contacts
            .iter()
            .enumerate()
            .find(|(index, contact)| *index != at && contact.hold == Hold::Gesture)
            .map(|(_, contact)| contact.at);
        let (Some(other), Some(node)) = (other, self.touch.gesture) else {
            return;
        };
        let apart = |finger: Point| (finger.x - other.x).hypot(finger.y - other.y).max(1.0);
        self.run_gesture(
            node,
            phase,
            Point {
                x: (now.x + other.x) / 2.0,
                y: (now.y + other.y) / 2.0,
            },
            apart(now) / apart(before),
            Point {
                x: (now.x - before.x) / 2.0,
                y: (now.y - before.y) / 2.0,
            },
        );
    }

    /// Routes one step of a touchpad gesture to the node under the pointer at
    /// its start, for as long as that node takes input.
    pub(crate) fn touchpad_gesture(&mut self, phase: GesturePhase, scale: f32, delta: Point) {
        if phase == GesturePhase::Started {
            let chain = self.chain(self.hit_any(self.pointer, false));
            self.touch.touchpad = self.gesture_target(&chain, None);
        }
        let Some(node) = self.touch.touchpad else {
            return;
        };
        let phase = if phase == GesturePhase::Changed && !self.can_receive_input(node) {
            GesturePhase::Cancelled
        } else {
            phase
        };
        if matches!(phase, GesturePhase::Ended | GesturePhase::Cancelled) {
            self.touch.touchpad = None;
        }
        self.run_gesture(node, phase, self.pointer, scale, delta);
    }

    fn run_gesture(
        &mut self,
        id: WidgetId,
        phase: GesturePhase,
        position: Point,
        scale: f32,
        delta: Point,
    ) {
        let position = self.local_position(id, position);
        let delta = self.step_between(id, Point::default(), delta);
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        if let Some(handler) = self
            .nodes
            .get_mut(id)
            .and_then(|node| node.handlers.watchers.as_mut())
            .and_then(|watchers| watchers.gesture.as_mut())
        {
            owner.with(|| {
                handler(GestureEvent {
                    phase,
                    position,
                    scale,
                    delta,
                });
            });
        }
    }
}

#[cfg(test)]
#[path = "touch_tests.rs"]
mod tests;
