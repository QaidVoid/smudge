//! What is copied and pasted, and how content goes from one program to another.
//!
//! A window that nobody sees owns what the app offers and receives what it asks for.
//! Content that is too long for one request goes in parts, each of which the receiver
//! takes away before the next one comes. The other program decides how fast that goes and
//! whether it ends, so every transfer has a limit for its length and for its time.

use std::collections::VecDeque;
use std::mem;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use smudge_core::channel::UiSender;
use smudge_core::clipboard::{Clipboard, CopiedImage, PastedImage, Reading};
use smudge_core::diagnostics::warn;
use web_time::Instant;
use x11rb::NONE;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, PropertyNotifyEvent, SelectionNotifyEvent, SelectionRequestEvent,
    Timestamp, Window, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use super::Shell;
use crate::exchange::{
    Content, IMAGE_STALL, IMAGE_TIMEOUT, LATER_TIMEOUT, PNG_MIME, Part, READ_LIMIT, READ_TIMEOUT,
    SEND_STALL, TEXT_MIMES, text_of,
};

/// The most bytes that one property carries. More of them go in parts.
const PART: usize = 256 * 1024;

/// How many bytes are read of a property at once.
const PIECE: u32 = 1 << 20;

/// How many types another program can offer.
const TYPES: u32 = 1024;

/// How many contents another program can ask for at once.
const TOGETHER: usize = 64;

/// How many programs can take content in parts at the same time.
const SENDS: usize = 32;

/// How many properties take turns, so that a late answer is not taken for the next one.
const TURNS: usize = 8;

/// How long the app stays for a program that keeps the clipboard when it ends.
const HAND_OVER: Duration = Duration::from_millis(200);

/// How long the app then stays for those that still take content from it.
const LAST_SENDS: Duration = Duration::from_secs(2);

/// How long an image still has to arrive once the app reads something newer. It is less
/// than [`READ_TIMEOUT`], so that an app that waits for the newer content gets it.
const GIVE_WAY: Duration = Duration::from_millis(500);

/// How long another program waits for an image that the app still encodes.
const ENCODING: Duration = Duration::from_secs(30);

/// How often the app looks whether an image is encoded while it waits for something else.
const LOOK: Duration = Duration::from_millis(5);

/// What the app has and gets of the selections.
#[derive(Default)]
pub(super) struct Selections {
    /// The window that nobody sees, once something was copied, pasted or dragged.
    window: Option<Window>,
    owned: Vec<Owned>,
    sends: Vec<Sending>,
    /// Who asked for an image that is not encoded yet, and until when they wait.
    waiting: Vec<(SelectionRequestEvent, Instant)>,
    /// What the app reads, of which the first one is under way.
    reads: VecDeque<Read>,
    /// How many reads have begun.
    count: usize,
    /// What the last read brought that the app waits for.
    kept: Option<Option<Vec<u8>>>,
    /// Whether the program that keeps the clipboard has taken it.
    is_saved: bool,
}

/// What the app offers under a selection.
struct Owned {
    selection: Atom,
    /// The content for each type, the best one first.
    types: Vec<(Atom, Offered)>,
    /// What the app itself gets.
    content: Option<Arc<Content>>,
}

/// What the app offers under a type.
pub(super) enum Offered {
    /// These bytes.
    Bytes(Arc<[u8]>),
    /// The copied image, which is encoded once somebody asks for it.
    Image(Arc<Content>),
}

impl Selections {
    /// Returns the image offered under `selection` that is still to be encoded, and its
    /// type.
    fn unencoded(&self, selection: Atom) -> Option<(Atom, &Arc<Content>)> {
        let mut owned = self.owned.iter();
        let owned = owned.find(|one| one.selection == selection)?;
        owned
            .types
            .iter()
            .find_map(|(kind, offered)| match offered {
                Offered::Image(content) if !content.is_encoded() => Some((*kind, content)),
                _ => None,
            })
    }
}

/// Content that goes to another program in parts.
struct Sending {
    to: Window,
    property: Atom,
    kind: Atom,
    bytes: Arc<[u8]>,
    /// How much of it went out.
    sent: usize,
    /// When the other program took the last part.
    since: Instant,
}

/// What the app reads from another program.
struct Read {
    selection: Atom,
    /// The property that it comes in, once it was asked for.
    property: Atom,
    step: Step,
    /// The types that it can still ask for, the best one last.
    kinds: Vec<Atom>,
    answer: Answer,
    /// The time of the event that lets the app ask.
    time: Timestamp,
    bytes: Vec<u8>,
    /// Until when all of it has to be there, once it was asked for.
    until: Option<Instant>,
    /// When the other program last said something.
    since: Instant,
}

/// How far a read is.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// The names of the types come next.
    Types,
    /// The content comes next.
    Content,
    /// The content comes in parts.
    Parts,
}

/// Who gets what was read.
enum Answer {
    /// The app, in a later frame.
    Later(UiSender<Option<String>>),
    /// The app, in a later frame, which can decode these types.
    Image(&'static [&'static str], UiSender<Option<PastedImage>>),
    /// The app, which waits.
    Now,
    /// The drag that is over the app, which has this part.
    Drag(Part),
}

impl Read {
    /// Returns how many bytes it may have.
    fn limit(&self) -> usize {
        match self.answer {
            Answer::Drag(part) => part.limit(),
            _ => READ_LIMIT,
        }
    }

    /// Returns how long the other program may say nothing.
    fn stall(&self) -> Duration {
        match self.answer {
            Answer::Image(..) => IMAGE_STALL,
            _ => READ_TIMEOUT,
        }
    }
}

impl Shell {
    /// Returns the numbers of `names`, in their order.
    pub(super) fn intern<'a>(&self, names: impl Iterator<Item = &'a str>) -> Vec<Atom> {
        let asked = names.map(|name| self.connection.intern_atom(false, name.as_bytes()).ok());
        let asked: Vec<_> = asked.collect();
        let each = asked.into_iter();
        each.map(|asked| {
            let answer = asked.and_then(|asked| asked.reply().ok());
            answer.map_or(NONE, |answer| answer.atom)
        })
        .collect()
    }

    /// Returns the window that owns and receives content, which opens the first time.
    pub(super) fn exchange(&self) -> Option<Window> {
        if let Some(window) = self.selections.borrow().window {
            return Some(window);
        }
        let connection = &self.connection;
        let window = connection.generate_id().ok()?;
        let hears = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        let kind = WindowClass::INPUT_ONLY;
        connection
            .create_window(0, window, self.root, -1, -1, 1, 1, 0, kind, 0, &hears)
            .ok()?;
        self.selections.borrow_mut().window = Some(window);
        Some(window)
    }

    /// Returns whether `window` is the one that owns and receives content.
    pub(super) fn is_exchange(&self, window: Window) -> bool {
        self.selections.borrow().window == Some(window)
    }

    /// Offers `types` under `selection`, and returns whether the server took the offer.
    pub(super) fn offer(
        &self,
        selection: Atom,
        types: Vec<(Atom, Offered)>,
        content: Option<Arc<Content>>,
    ) -> bool {
        let Some(window) = self.exchange() else {
            return false;
        };
        let connection = &self.connection;
        let _ = connection.set_selection_owner(window, selection, x11rb::CURRENT_TIME);
        let owner = connection.get_selection_owner(selection);
        let owner = owner.ok().and_then(|owner| owner.reply().ok());
        if owner.is_none_or(|owner| owner.owner != window) {
            warn("the X server refused the content that the app offers");
            return false;
        }
        self.refuse_waiting(selection);
        let mut selections = self.selections.borrow_mut();
        selections.owned.retain(|one| one.selection != selection);
        selections.owned.push(Owned {
            selection,
            types,
            content,
        });
        true
    }

    /// Offers nothing under `selection` anymore.
    pub(super) fn take_back(&self, selection: Atom) {
        let mut selections = self.selections.borrow_mut();
        let before = selections.owned.len();
        selections.owned.retain(|one| one.selection != selection);
        if selections.owned.len() != before {
            let time = x11rb::CURRENT_TIME;
            let _ = self.connection.set_selection_owner(NONE, selection, time);
        }
    }

    /// Notes that another program offers something under `selection`.
    pub(super) fn hear_selection_clear(&self, owner: Window, selection: Atom) {
        if self.is_exchange(owner) {
            self.refuse_waiting(selection);
            let mut selections = self.selections.borrow_mut();
            selections.owned.retain(|one| one.selection != selection);
        }
    }

    /// Gives another program what it asks for, once that is there.
    pub(super) fn hear_selection_request(&self, event: &SelectionRequestEvent) {
        let mut selections = self.selections.borrow_mut();
        let image = selections.unencoded(event.selection);
        let image = image.filter(|(kind, _)| [*kind, self.atoms.MULTIPLE].contains(&event.target));
        let Some(content) = image.map(|(_, content)| Arc::clone(content)) else {
            drop(selections);
            return self.answer_request(event);
        };
        let mut waiting = selections.waiting.iter();
        let is_begun = waiting.any(|(other, _)| other.selection == event.selection);
        if selections.waiting.len() >= TOGETHER {
            drop(selections);
            return self.refuse(event);
        }
        let until = Instant::now() + ENCODING;
        selections.waiting.push((*event, until));
        if !is_begun {
            let ringer = Arc::clone(&self.ringer);
            let _ = std::thread::Builder::new()
                .name("smudge-clipboard-encode".into())
                .spawn(move || {
                    content.bytes(PNG_MIME);
                    ringer.ring();
                });
        }
    }

    /// Answers those who waited for an image that is encoded now, and refuses those who
    /// waited too long.
    pub(super) fn answer_waiting(&self) {
        let now = Instant::now();
        let mut selections = self.selections.borrow_mut();
        if selections.waiting.is_empty() {
            return;
        }
        let waiting = mem::take(&mut selections.waiting);
        let is_over = |(event, until): &(SelectionRequestEvent, Instant)| {
            *until <= now || selections.unencoded(event.selection).is_none()
        };
        let (over, waiting): (Vec<_>, Vec<_>) = waiting.into_iter().partition(is_over);
        selections.waiting = waiting;
        drop(selections);
        for (event, _) in over {
            self.answer_request(&event);
        }
    }

    /// Refuses those who wait for an image under `selection`, which the app offers no
    /// longer.
    fn refuse_waiting(&self, selection: Atom) {
        let mut selections = self.selections.borrow_mut();
        let of_it =
            |(event, _): &mut (SelectionRequestEvent, Instant)| event.selection == selection;
        let refused: Vec<_> = selections.waiting.extract_if(.., of_it).collect();
        drop(selections);
        for (event, _) in refused {
            self.refuse(&event);
        }
    }

    fn refuse(&self, event: &SelectionRequestEvent) {
        self.answer_with(event, NONE);
    }

    fn answer_request(&self, event: &SelectionRequestEvent) {
        // An old program names no property and expects the content in the one that has
        // the name of the type.
        let property = if event.property == NONE {
            event.target
        } else {
            event.property
        };
        let gives = if event.target == self.atoms.MULTIPLE {
            self.give_several(event, property)
        } else {
            self.give(event.requestor, event.selection, event.target, property)
        };
        self.answer_with(event, if gives { property } else { NONE });
    }

    /// Says that what `event` asks for is in `property`, or that there is nothing.
    fn answer_with(&self, event: &SelectionRequestEvent, property: Atom) {
        let answer = SelectionNotifyEvent {
            response_type: x11rb::protocol::xproto::SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: event.time,
            requestor: event.requestor,
            selection: event.selection,
            target: event.target,
            property,
        };
        let _ = self
            .connection
            .send_event(false, event.requestor, EventMask::NO_EVENT, answer);
    }

    /// Gives all the types that a list in `property` names, and marks those in the list
    /// that are missing.
    fn give_several(&self, event: &SelectionRequestEvent, property: Atom) -> bool {
        let (to, pair) = (event.requestor, self.atoms.ATOM_PAIR);
        let length = 2 * TOGETHER as u32;
        let sent = self
            .connection
            .get_property(false, to, property, pair, 0, length);
        let Some(list) = sent.ok().and_then(|sent| sent.reply().ok()) else {
            return false;
        };
        let mut list: Vec<Atom> = list.value32().into_iter().flatten().collect();
        for [target, property] in list.as_chunks_mut().0 {
            if *target == self.atoms.MULTIPLE || !self.give(to, event.selection, *target, *property)
            {
                *property = NONE;
            }
        }
        let mode = PropMode::REPLACE;
        let _ = self
            .connection
            .change_property32(mode, to, property, pair, &list);
        !list.is_empty()
    }

    /// Writes what the app offers under `selection` as `target` into the `property` of
    /// the window `to`, and returns whether there is such content.
    fn give(&self, to: Window, selection: Atom, target: Atom, property: Atom) -> bool {
        let mut selections = self.selections.borrow_mut();
        let selections = &mut *selections;
        let mut owned = selections.owned.iter();
        let Some(owned) = owned.find(|one| one.selection == selection) else {
            return false;
        };
        let connection = &self.connection;
        let mode = PropMode::REPLACE;
        if target == self.atoms.TARGETS {
            let own = [self.atoms.TARGETS, self.atoms.MULTIPLE];
            let each = own.into_iter().chain(owned.types.iter().map(|one| one.0));
            let types: Vec<Atom> = each.collect();
            let kind = AtomEnum::ATOM;
            return connection
                .change_property32(mode, to, property, kind, &types)
                .is_ok();
        }
        // Who asks again for the same property gave up what still goes there.
        let sends = &mut selections.sends;
        sends.retain(|send| send.to != to || send.property != property);
        let content = owned.types.iter().find(|(kind, _)| *kind == target);
        let bytes = content.and_then(|(_, offered)| match offered {
            Offered::Bytes(bytes) => Some(Arc::clone(bytes)),
            Offered::Image(content) if content.is_encoded() => content.bytes(PNG_MIME),
            Offered::Image(_) => None,
        });
        let Some(bytes) = bytes else {
            return false;
        };
        if bytes.len() <= self.part() {
            return connection
                .change_property8(mode, to, property, target, &bytes)
                .is_ok();
        }
        let is_own = self.selections_window_is(to, selections.window);
        if selections.sends.len() >= SENDS || is_own {
            return false;
        }
        let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        let _ = connection.change_window_attributes(to, &hears);
        let length = [u32::try_from(bytes.len()).unwrap_or(u32::MAX)];
        let _ = connection.change_property32(mode, to, property, self.atoms.INCR, &length);
        selections.sends.push(Sending {
            to,
            property,
            kind: target,
            bytes,
            sent: 0,
            since: Instant::now(),
        });
        true
    }

    /// Returns whether `window` belongs to this app, whose windows keep the events that
    /// they asked for.
    fn selections_window_is(&self, window: Window, exchange: Option<Window>) -> bool {
        Some(window) == exchange || window == self.root || self.window(window).is_some()
    }

    /// Returns how many bytes go out in one part.
    fn part(&self) -> usize {
        let longest = self.connection.maximum_request_bytes();
        PART.min(longest.saturating_sub(64)).max(1)
    }

    /// Goes on with a transfer in parts after the property that `event` is about changed.
    /// Returns whether it is about one.
    pub(super) fn hear_transfer(&self, event: &PropertyNotifyEvent) -> bool {
        if event.state == Property::DELETE {
            return self.send_part(event.window, event.atom);
        }
        if !self.is_exchange(event.window) {
            return false;
        }
        let selections = self.selections.borrow();
        let read = selections.reads.front();
        let comes =
            read.is_some_and(|read| read.step == Step::Parts && read.property == event.atom);
        drop(selections);
        if comes {
            self.receive_part(event.window);
        }
        true
    }

    /// Sends the next part to the window `to`, which took the last one. The end is a part
    /// without content.
    fn send_part(&self, to: Window, property: Atom) -> bool {
        let part = self.part();
        let mut selections = self.selections.borrow_mut();
        let mut sends = selections.sends.iter();
        let at = sends.position(|send| send.to == to && send.property == property);
        let Some(at) = at else {
            return false;
        };
        let send = &mut selections.sends[at];
        let rest = &send.bytes[send.sent..];
        let next = &rest[..rest.len().min(part)];
        let mode = PropMode::REPLACE;
        let _ = self
            .connection
            .change_property8(mode, to, property, send.kind, next);
        send.sent += next.len();
        send.since = Instant::now();
        if next.is_empty() {
            selections.sends.remove(at);
            self.stop_hearing(&selections.sends, to);
        }
        true
    }

    /// Hears no more of the window `to`, unless one of `sends` still goes there.
    fn stop_hearing(&self, sends: &[Sending], to: Window) {
        if !sends.iter().any(|send| send.to == to) {
            let nothing = ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT);
            let _ = self.connection.change_window_attributes(to, &nothing);
        }
    }

    /// Reads the text or the image of `selection`, which another program has.
    fn read_copy(&self, selection: Atom, answer: Answer) {
        self.read(
            selection,
            Step::Types,
            Vec::new(),
            answer,
            x11rb::CURRENT_TIME,
        );
    }

    /// Reads the `part` of the drag that is over the app, which has it as `kinds`, the best
    /// one last. The server lets it do so at `time`.
    pub(super) fn read_drag(&self, part: Part, kinds: Vec<Atom>, time: Timestamp) {
        let selection = self.atoms.XdndSelection;
        self.read(selection, Step::Content, kinds, Answer::Drag(part), time);
    }

    /// Stops reading a drag that left.
    pub(super) fn stop_reading_drag(&self) {
        self.forget_reads(|answer| matches!(answer, Answer::Drag(_)));
    }

    /// Ends the reads whose answer nobody waits for.
    fn forget_reads(&self, is_over: impl Fn(&Answer) -> bool) {
        let mut selections = self.selections.borrow_mut();
        let first = selections.reads.front();
        let is_first = first.is_some_and(|read| is_over(&read.answer));
        selections.reads.retain(|read| !is_over(&read.answer));
        drop(selections);
        if is_first {
            self.begin_read();
        }
    }

    fn read(&self, selection: Atom, step: Step, kinds: Vec<Atom>, answer: Answer, time: Timestamp) {
        let mut selections = self.selections.borrow_mut();
        selections.reads.push_back(Read {
            selection,
            property: NONE,
            step,
            kinds,
            answer,
            time,
            bytes: Vec::new(),
            until: None,
            since: Instant::now(),
        });
        if let Some(first) = selections.reads.front_mut()
            && matches!(first.answer, Answer::Image(..))
        {
            let soon = Instant::now() + GIVE_WAY;
            first.until = first.until.map(|until| until.min(soon));
        }
        let is_first = selections.reads.len() == 1;
        drop(selections);
        if is_first {
            self.begin_read();
        }
    }

    /// Asks for what is to be read next, unless there is nothing.
    fn begin_read(&self) {
        let Some(window) = self.exchange() else {
            return;
        };
        let turn = self.selections.borrow().count % TURNS;
        let property = self.intern(std::iter::once(&*format!("_SMUDGE_{turn}")))[0];
        let mut selections = self.selections.borrow_mut();
        let selections = &mut *selections;
        let is_last = selections.reads.len() == 1;
        let Some(read) = selections.reads.front_mut() else {
            return;
        };
        selections.count += 1;
        let now = Instant::now();
        read.property = property;
        read.since = now;
        read.until = Some(match read.answer {
            Answer::Now => now + READ_TIMEOUT,
            Answer::Image(..) if is_last => now + IMAGE_TIMEOUT,
            Answer::Image(..) => now + GIVE_WAY,
            _ => now + LATER_TIMEOUT,
        });
        let target = match read.step {
            Step::Types => self.atoms.TARGETS,
            _ => read.kinds.pop().unwrap_or(NONE),
        };
        let connection = &self.connection;
        let _ = connection.delete_property(window, property);
        let _ = connection.convert_selection(window, read.selection, target, property, read.time);
        let _ = connection.flush();
    }

    /// Takes the answer of another program.
    pub(super) fn hear_selection(&self, event: &SelectionNotifyEvent) {
        let Some(window) = self.exchange().filter(|own| *own == event.requestor) else {
            return;
        };
        if event.selection == self.atoms.CLIPBOARD_MANAGER {
            self.selections.borrow_mut().is_saved = true;
            return;
        }
        let selection = event.selection;
        let (step, images, property) = {
            let mut selections = self.selections.borrow_mut();
            let Some(read) = selections.reads.front_mut() else {
                return;
            };
            let is_answer = read.selection == event.selection
                && read.step != Step::Parts
                && [NONE, read.property].contains(&event.property);
            if !is_answer {
                return;
            }
            read.since = Instant::now();
            let wanted = match read.answer {
                Answer::Image(types, _) => Some(types),
                _ => None,
            };
            (read.step, wanted, read.property)
        };
        let is_missing = event.property == NONE;
        if step == Step::Types {
            let types = if is_missing {
                Vec::new()
            } else {
                self.types_in(window, property)
            };
            let wanted = images.unwrap_or(&TEXT_MIMES);
            let mut names = self.intern(wanted.iter().copied());
            names.reverse();
            if is_missing && images.is_none() {
                // A program that cannot list its types may still have a text.
                names = vec![self.atoms.UTF8_STRING];
            } else {
                names.retain(|name| types.contains(name));
            }
            if let Some(read) = self.selections.borrow_mut().reads.front_mut() {
                read.step = Step::Content;
                read.kinds = names;
            }
            return self.ask_for_text(window, selection, property);
        }
        if is_missing {
            return self.ask_for_text(window, selection, property);
        }
        let limit = self.limit();
        match self.take_property(window, property, limit) {
            Some((kind, _)) if kind == self.atoms.INCR => {
                if let Some(read) = self.selections.borrow_mut().reads.front_mut() {
                    read.step = Step::Parts;
                }
                let _ = self.connection.flush();
            }
            Some((_, bytes)) => self.finish_read(Some(bytes)),
            None => self.finish_read(None),
        }
    }

    /// Asks for the best type that is left. Some programs refuse a type that they list.
    fn ask_for_text(&self, window: Window, selection: Atom, property: Atom) {
        let mut selections = self.selections.borrow_mut();
        let next = selections
            .reads
            .front_mut()
            .and_then(|read| Some((read.kinds.pop()?, read.time)));
        drop(selections);
        let Some((kind, time)) = next else {
            return self.finish_read(None);
        };
        let connection = &self.connection;
        let _ = connection.convert_selection(window, selection, kind, property, time);
        let _ = connection.flush();
    }

    /// Returns how much the read that is under way may bring.
    fn limit(&self) -> usize {
        let selections = self.selections.borrow();
        selections.reads.front().map_or(0, Read::limit)
    }

    /// Returns the types in the `property` of `window`.
    pub(super) fn types_in(&self, window: Window, property: Atom) -> Vec<Atom> {
        let kind = AtomEnum::ATOM;
        let sent = self
            .connection
            .get_property(false, window, property, kind, 0, TYPES);
        let types = sent.ok().and_then(|sent| sent.reply().ok());
        types
            .iter()
            .flat_map(|types| types.value32().into_iter().flatten())
            .collect()
    }

    /// Takes the next part of what comes in parts.
    fn receive_part(&self, window: Window) {
        let (property, room) = {
            let selections = self.selections.borrow();
            let Some(read) = selections.reads.front() else {
                return;
            };
            (read.property, read.limit() - read.bytes.len())
        };
        let Some((_, part)) = self.take_property(window, property, room) else {
            return self.finish_read(None);
        };
        let mut selections = self.selections.borrow_mut();
        let Some(read) = selections.reads.front_mut() else {
            return;
        };
        read.since = Instant::now();
        if part.is_empty() {
            let bytes = mem::take(&mut read.bytes);
            drop(selections);
            return self.finish_read(Some(bytes));
        }
        read.bytes.extend_from_slice(&part);
        drop(selections);
        let _ = self.connection.flush();
    }

    /// Reads and deletes the `property` of `window`, with its type. Returns `None` if it
    /// has more than `limit` bytes.
    fn take_property(
        &self,
        window: Window,
        property: Atom,
        limit: usize,
    ) -> Option<(Atom, Vec<u8>)> {
        let mut bytes = Vec::new();
        loop {
            let from = (bytes.len() / 4) as u32;
            let any = AtomEnum::ANY;
            let piece = self
                .connection
                .get_property(true, window, property, any, from, PIECE / 4);
            let piece = piece.ok()?.reply().ok()?;
            let length = bytes.len() + piece.value.len() + piece.bytes_after as usize;
            if length > limit {
                let _ = self.connection.delete_property(window, property);
                return None;
            }
            let is_last = piece.bytes_after == 0 || piece.value.is_empty();
            if bytes.is_empty() {
                bytes = piece.value;
            } else {
                bytes.extend_from_slice(&piece.value);
            }
            if is_last {
                return Some((piece.type_, bytes));
            }
        }
    }

    /// Hands over what was read, or that nothing came, and begins the next read.
    fn finish_read(&self, bytes: Option<Vec<u8>>) {
        let read = self.selections.borrow_mut().reads.pop_front();
        match read.map(|read| read.answer) {
            Some(Answer::Later(answer)) => {
                let _ = answer.send(text_of(bytes));
            }
            Some(Answer::Image(_, answer)) => {
                let bytes = bytes.filter(|bytes| !bytes.is_empty());
                let _ = answer.send(bytes.map(PastedImage::Encoded));
            }
            Some(Answer::Now) => self.selections.borrow_mut().kept = Some(bytes),
            Some(Answer::Drag(part)) => self.take_dragged(part, bytes),
            None => {}
        }
        self.begin_read();
    }

    /// Returns whether content still goes to another program.
    pub(super) fn is_sending(&self) -> bool {
        !self.selections.borrow().sends.is_empty()
    }

    /// Returns when a transfer that goes no further ends.
    pub(super) fn next_stall(&self) -> Option<Instant> {
        let selections = self.selections.borrow();
        let sends = selections.sends.iter().map(|send| send.since + SEND_STALL);
        let read = selections.reads.front().and_then(|read| {
            let until = read.until?;
            Some(until.min(read.since + read.stall()))
        });
        let waiting = selections.waiting.iter().map(|(_, until)| *until);
        sends.chain(read).chain(waiting).min()
    }

    /// Ends the transfers that go no further.
    pub(super) fn end_stalled(&self) {
        let now = Instant::now();
        let mut selections = self.selections.borrow_mut();
        let is_stalled = |send: &mut Sending| send.since + SEND_STALL <= now;
        let ended: Vec<_> = selections.sends.extract_if(.., is_stalled).collect();
        for send in ended {
            self.stop_hearing(&selections.sends, send.to);
        }
        let is_over = selections.reads.front().is_some_and(|read| {
            read.since + read.stall() <= now || read.until.is_some_and(|until| until <= now)
        });
        drop(selections);
        if is_over {
            self.finish_read(None);
        }
    }

    /// Reads what the server says until `is_done`, at most until `until`.
    fn wait_until(&self, until: Instant, is_done: impl Fn(&Selections) -> bool) {
        while !is_done(&self.selections.borrow()) && Instant::now() < until {
            match self.connection.poll_for_event() {
                Ok(Some(event)) => self.hear(&event),
                Ok(None) => {
                    let _ = self.connection.flush();
                    let next = self.next_stall().map_or(until, |next| next.min(until));
                    let mut left = next.saturating_duration_since(Instant::now());
                    if !self.selections.borrow().waiting.is_empty() {
                        left = left.min(LOOK);
                    }
                    if super::watch(&self.connection, None, Some(left)).is_err() {
                        return;
                    }
                    self.answer_waiting();
                    self.end_stalled();
                }
                Err(_) => return,
            }
        }
    }

    /// Lets the program that keeps the clipboard, if there is one, have what the app
    /// copied. A secret ends with the app. Those who are still taking content get the rest
    /// of it, as long as that is soon.
    pub(super) fn save_clipboard(&self) {
        let is_offered = self.offer_to_manager();
        let is_busy = |selections: &Selections| {
            !selections.waiting.is_empty() || !selections.sends.is_empty()
        };
        if is_offered {
            let until = Instant::now() + HAND_OVER;
            self.wait_until(until, |selections| {
                selections.is_saved || is_busy(selections)
            });
        }
        if is_busy(&self.selections.borrow()) {
            self.wait_until(Instant::now() + LAST_SENDS, |selections| {
                !is_busy(selections) && (selections.is_saved || !is_offered)
            });
            // The server can drop the last part if the connection ends before it read that.
            let _ = self.connection.sync();
        }
    }

    /// Asks the program that keeps the clipboard to take what the app copied. Returns
    /// whether there are both.
    fn offer_to_manager(&self) -> bool {
        let selections = self.selections.borrow();
        let clipboard = self.atoms.CLIPBOARD;
        let mut owned = selections.owned.iter();
        let has_copy = owned.any(|one| {
            let content = one.content.as_ref();
            one.selection == clipboard && content.is_some_and(|content| !content.is_secret())
        });
        let window = selections.window.filter(|_| has_copy);
        drop(selections);
        let Some(window) = window else {
            return false;
        };
        let connection = &self.connection;
        let manager = self.atoms.CLIPBOARD_MANAGER;
        let owner = connection.get_selection_owner(manager);
        let owner = owner.ok().and_then(|owner| owner.reply().ok());
        if owner.is_none_or(|owner| owner.owner == NONE) {
            return false;
        }
        let (target, time) = (self.atoms.SAVE_TARGETS, x11rb::CURRENT_TIME);
        let _ = connection.convert_selection(window, manager, target, clipboard, time);
        true
    }
}

/// The clipboard of the server, or what was selected last.
pub(super) struct X11Clipboard {
    shell: Rc<Shell>,
    selection: Atom,
    /// The clipboard of what was selected last, beside that of the copies.
    selected: Option<Box<X11Clipboard>>,
}

impl X11Clipboard {
    pub(super) fn new(shell: &Rc<Shell>) -> X11Clipboard {
        let of = |selection, selected| X11Clipboard {
            shell: Rc::clone(shell),
            selection,
            selected,
        };
        let selected = of(AtomEnum::PRIMARY.into(), None);
        of(shell.atoms.CLIPBOARD, Some(Box::new(selected)))
    }

    /// Returns what the app itself copied, as long as nobody else did.
    fn own(&self) -> Option<Arc<Content>> {
        let selections = self.shell.selections.borrow();
        let mut owned = selections.owned.iter();
        let own = owned.find(|one| one.selection == self.selection)?;
        own.content.clone()
    }

    fn copy(&self, content: Arc<Content>) -> bool {
        let names: Vec<_> = content.types().collect();
        let kinds = self.shell.intern(names.iter().copied());
        let each = names.iter().zip(kinds).filter_map(|(name, kind)| {
            let offered = if *name == PNG_MIME {
                Offered::Image(Arc::clone(&content))
            } else {
                Offered::Bytes(content.bytes(name)?)
            };
            Some((kind, offered))
        });
        let types = each.collect();
        self.shell.offer(self.selection, types, Some(content))
    }
}

impl Clipboard for X11Clipboard {
    fn get(&mut self) -> Option<String> {
        if let Some(own) = self.own() {
            return own.own_text().map(String::from);
        }
        let shell = &self.shell;
        shell.selections.borrow_mut().kept = None;
        shell.read_copy(self.selection, Answer::Now);
        shell.wait_until(Instant::now() + READ_TIMEOUT, |selections| {
            selections.kept.is_some()
        });
        let kept = shell.selections.borrow_mut().kept.take();
        if kept.is_none() {
            shell.forget_reads(|answer| matches!(answer, Answer::Now));
        }
        text_of(kept.flatten())
    }

    fn read(&mut self) -> Reading {
        if let Some(own) = self.own() {
            return Reading::Done(own.own_text().map(String::from));
        }
        let (shell, selection) = (Rc::clone(&self.shell), self.selection);
        Reading::Waits(Box::new(move |answer| {
            shell.read_copy(selection, Answer::Later(answer));
        }))
    }

    fn try_set_image(&mut self, copy: CopiedImage) -> bool {
        self.selected.is_some() && self.copy(Content::image(copy))
    }

    fn read_image(&mut self, types: &'static [&'static str]) -> Reading<PastedImage> {
        if self.selected.is_none() {
            return Reading::Done(None);
        }
        if let Some(own) = self.own() {
            return Reading::Done(own.own_image());
        }
        let (shell, selection) = (Rc::clone(&self.shell), self.selection);
        Reading::Waits(Box::new(move |answer| {
            shell.read_copy(selection, Answer::Image(types, answer));
        }))
    }

    fn set(&mut self, text: String) {
        self.try_set(text);
    }

    fn try_set(&mut self, text: String) -> bool {
        self.copy(Content::text(text, false))
    }

    fn try_set_sensitive(&mut self, text: String) -> bool {
        self.copy(Content::text(text, true))
    }

    fn try_set_sensitive_for_cut(&mut self, text: String) -> bool {
        self.copy(Content::text(text, true))
    }

    fn selection(&mut self) -> Option<&mut dyn Clipboard> {
        let selected = self.selected.as_mut()?;
        Some(&mut **selected)
    }
}
