//! What is dragged between this app and other programs.
//!
//! The program where a drag begins looks for the window under the pointer itself, and the
//! two programs tell each other how it goes in messages. The content is a selection like
//! the clipboard. A drag of the app over its own windows needs no message.

use std::mem;

use smudge_core::app::DragOut;
use smudge_core::diagnostics::warn;
use smudge_core::drag::{DragAction, DragActions};
use smudge_core::geometry::{PixelRect, Point};
use smudge_core::input::InputEvent;
use smudge_core::window::{Cursor, SurfaceId};
use web_time::Instant;
use x11rb::NONE;
use x11rb::connection::Connection as _;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xinput::{self, ButtonPressEvent, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ClipOrdering, ColormapAlloc,
    ConfigureWindowAux, ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, GrabMode,
    GrabStatus, PropMode, Rectangle, Timestamp, Window, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use super::Shell;
use super::present::put_strips;
use super::selection::Offered;
use crate::drag_out::{DragIcon, DragNews};
use crate::exchange::{Dragged, Hears, Part, READ_TIMEOUT, SEND_STALL, TEXT_MIMES, types_of};

/// The version of the messages, and the oldest one that this backend can talk to.
const VERSION: u32 = 5;
const OLDEST: u32 = 3;

/// How deep the windows of a program lie in each other at most.
const DEPTH: usize = 32;

/// The number of the primary button.
const PRIMARY: u32 = 1;

/// The bit that Shift has among the modifiers.
const SHIFT: u32 = 1;

/// A drag of another program that is over a window of the app.
pub(super) struct Incoming {
    source: Window,
    version: u32,
    /// Whether it carries a list of files or links.
    has_list: bool,
    /// The types of its text, the best one first, unless the app takes none.
    texts: Vec<Atom>,
    /// Whether the source waits to hear if the app takes the drag.
    is_asked: bool,
    /// The window that it is over, and where, once the source said so.
    over: Window,
    at: Option<Point>,
    /// The time that lets the app read it.
    time: Timestamp,
    content: Content,
    /// Whether it fell and waits for its content.
    is_dropped: bool,
}

impl Incoming {
    /// Returns whether it has anything that the app takes.
    fn is_wanted(&self) -> bool {
        self.has_list || !self.texts.is_empty()
    }

    /// Returns what the app hears while it is over `position`.
    fn hovers(&self, position: Point) -> Option<InputEvent> {
        match &self.content {
            Content::Known(content) => Some(content.hovers(position)),
            Content::Unknown if !self.texts.is_empty() => {
                Some(InputEvent::TextHovered { position })
            }
            _ if self.has_list => Some(InputEvent::FileHovered {
                files: Vec::new(),
                position,
            }),
            _ if self.is_wanted() => Some(InputEvent::TextHovered { position }),
            _ => None,
        }
    }
}

/// How far the app is with what a drag carries.
enum Content {
    Unread,
    Reading,
    Known(Dragged),
    /// The list was read and has neither files nor links.
    Unknown,
}

/// A drag of the app.
pub(super) struct Outgoing {
    /// The pointer that drags.
    device: u16,
    types: Vec<Atom>,
    actions: DragActions,
    /// Where the pointer is on the desktop, and when it came there.
    at: (i32, i32),
    time: Timestamp,
    /// Whether Shift is down, which asks for the other action.
    turns: bool,
    /// Whether the pointer moved since the app last looked what is under it.
    is_moved: bool,
    over: Over,
    /// Since when the program where it fell has it.
    dropped: Option<Instant>,
    /// The picture beside the pointer, and where that begins from the pointer.
    icon: Option<(Window, (i32, i32))>,
}

/// What a drag of the app is over.
#[derive(Clone, Copy, PartialEq)]
enum Over {
    Nothing,
    /// A window of the app.
    Own(Window, (i32, i32)),
    /// A window of another program.
    Other(Target),
}

/// A window of another program that takes drags.
#[derive(Clone, Copy, PartialEq)]
struct Target {
    window: Window,
    /// The window that gets the messages for it.
    to: Window,
    version: u32,
    /// Whether it has not answered to the last place yet.
    waits: bool,
    /// Whether the pointer has another place than the target knows.
    is_behind: bool,
    /// What it would do with the drag.
    action: Option<DragAction>,
}

/// What the run loop has to tell the app about its own drag.
#[derive(Clone, Copy)]
pub(super) enum Told {
    Over(Option<(Window, (i32, i32))>),
    Dropped(Window, (i32, i32)),
    Ended(Option<DragAction>),
}

impl Shell {
    /// Says on `window` that it takes drags.
    pub(super) fn take_drags(&self, window: Window) {
        let (name, kind) = (self.atoms.XdndAware, AtomEnum::ATOM);
        let mode = PropMode::REPLACE;
        let _ = self
            .connection
            .change_property32(mode, window, name, kind, &[VERSION]);
    }

    /// Sends a message about a drag to the window `to`, which is about `window`.
    fn say(&self, to: Window, window: Window, kind: Atom, data: [u32; 5]) {
        let event = ClientMessageEvent::new(32, window, kind, data);
        let _ = self
            .connection
            .send_event(false, to, EventMask::NO_EVENT, event);
    }

    /// Takes a message about a drag, and returns whether `event` is one.
    pub(super) fn hear_drag(&self, event: &ClientMessageEvent) -> bool {
        let atoms = &self.atoms;
        let data = event.data.as_data32();
        let (kind, source) = (event.type_, data[0]);
        let known = [
            atoms.XdndEnter,
            atoms.XdndPosition,
            atoms.XdndLeave,
            atoms.XdndDrop,
            atoms.XdndStatus,
            atoms.XdndFinished,
        ];
        if event.format != 32 || !known.contains(&kind) {
            return false;
        }
        if kind == atoms.XdndStatus {
            self.hear_status(data);
        } else if kind == atoms.XdndFinished {
            self.hear_finished(data);
        } else if kind == atoms.XdndEnter {
            self.hear_enter(event.window, data);
        } else {
            let drag = self.incoming.borrow();
            let is_known = drag.as_ref().is_some_and(|drag| {
                drag.source == source && drag.over == event.window && !drag.is_dropped
            });
            drop(drag);
            if !is_known {
                return true;
            }
            if kind == atoms.XdndPosition {
                self.hear_position(data);
            } else if kind == atoms.XdndLeave {
                self.end_incoming();
            } else {
                self.hear_drop(data[2]);
            }
        }
        true
    }

    fn hear_enter(&self, over: Window, data: [u32; 5]) {
        self.end_incoming();
        let (source, version) = (data[0], data[1] >> 24);
        if version < OLDEST || self.window(over).is_none() {
            return;
        }
        let types = if data[1] & 1 == 1 {
            self.types_in(source, self.atoms.XdndTypeList)
        } else {
            data[2..].to_vec()
        };
        let mut texts = self.intern(TEXT_MIMES.into_iter());
        texts.retain(|kind| *kind != NONE && types.contains(kind));
        let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        let _ = self.connection.change_window_attributes(source, &hears);
        self.incoming.replace(Some(Incoming {
            source,
            version: version.min(VERSION),
            has_list: types.contains(&self.atoms.uri_list),
            texts,
            is_asked: false,
            over,
            at: None,
            time: x11rb::CURRENT_TIME,
            content: Content::Unread,
            is_dropped: false,
        }));
    }

    fn hear_position(&self, data: [u32; 5]) {
        let mut incoming = self.incoming.borrow_mut();
        let Some(drag) = incoming.as_mut() else {
            return;
        };
        let (x, y) = (data[2] >> 16, data[2] & 0xffff);
        let place = self
            .connection
            .translate_coordinates(self.root, drag.over, x as i16, y as i16);
        let place = place.ok().and_then(|place| place.reply().ok());
        if let (Some(place), Some(window)) = (place, self.window(drag.over)) {
            let along = |at: i16| f32::from(at) / window.scale();
            drag.at = Some(Point {
                x: along(place.dst_x),
                y: along(place.dst_y),
            });
        }
        drag.time = data[3];
        drag.is_asked = true;
    }

    /// Returns the window that a drag is over, once it is known where.
    pub(super) fn hovered(&self) -> Option<Window> {
        let incoming = self.incoming.borrow();
        let drag = incoming.as_ref().filter(|drag| drag.at.is_some())?;
        Some(drag.over)
    }

    /// Answers the source and tells the app where the drag is. The app `hears` of it.
    pub(super) fn answer_drag(&self, hears: Hears) {
        let mut incoming = self.incoming.borrow_mut();
        let Some(drag) = incoming.as_mut() else {
            return;
        };
        if !hears.text {
            drag.texts.clear();
        }
        if mem::take(&mut drag.is_asked) {
            self.answer_place(drag);
        }
        if hears.hover && drag.has_list && matches!(drag.content, Content::Unread) {
            drop(incoming);
            self.read_incoming(Part::List);
        }
    }

    /// Tells the source whether the app takes the drag, and the app where it is.
    fn answer_place(&self, drag: &Incoming) {
        // The second bit asks for every place, not only for those outside of a part.
        let answer = 2 | u32::from(drag.is_wanted());
        let action = if drag.is_wanted() {
            self.atoms.XdndActionCopy
        } else {
            NONE
        };
        let data = [drag.over, answer, 0, 0, action];
        self.say(drag.source, drag.source, self.atoms.XdndStatus, data);
        self.tell_hover(drag);
    }

    /// Tells the app where the drag is.
    fn tell_hover(&self, drag: &Incoming) {
        if let Some(event) = drag.at.and_then(|position| drag.hovers(position)) {
            self.tell(drag.over, event);
        }
    }

    fn hear_drop(&self, time: Timestamp) {
        let mut incoming = self.incoming.borrow_mut();
        let Some(drag) = incoming.as_mut() else {
            return;
        };
        drag.is_dropped = true;
        drag.time = time;
        match &drag.content {
            Content::Known(content) => {
                let content = content.clone();
                drop(incoming);
                self.finish_incoming(content);
            }
            Content::Reading => {}
            Content::Unread | Content::Unknown => {
                let reads_list = drag.has_list && matches!(drag.content, Content::Unread);
                drop(incoming);
                self.read_incoming(if reads_list { Part::List } else { Part::Text });
            }
        }
    }

    /// Reads a part of the drag over the app, or ends the drag if it does not have that.
    fn read_incoming(&self, part: Part) {
        let mut incoming = self.incoming.borrow_mut();
        let Some(drag) = incoming.as_mut() else {
            return;
        };
        let mut kinds = match part {
            Part::List => vec![self.atoms.uri_list],
            Part::Text => drag.texts.clone(),
        };
        if kinds.is_empty() {
            drop(incoming);
            return self.end_incoming();
        }
        kinds.reverse();
        drag.content = Content::Reading;
        let time = drag.time;
        drop(incoming);
        self.read_drag(part, kinds, time);
    }

    /// Takes the `part` of the drag that the app asked for.
    pub(super) fn take_dragged(&self, part: Part, bytes: Option<Vec<u8>>) {
        let content = bytes.and_then(|bytes| part.parse(bytes));
        let mut incoming = self.incoming.borrow_mut();
        let Some(drag) = incoming.as_mut() else {
            return;
        };
        if !drag.is_dropped {
            drag.content = content.map_or(Content::Unknown, Content::Known);
            return self.tell_hover(drag);
        }
        drop(incoming);
        match content {
            Some(content) => self.finish_incoming(content),
            None if part == Part::List => self.read_incoming(Part::Text),
            None => self.end_incoming(),
        }
    }

    /// Drops `content` on the app, and tells the source.
    fn finish_incoming(&self, content: Dragged) {
        let mut incoming = self.incoming.borrow_mut();
        let Some(drag) = incoming.as_ref() else {
            return;
        };
        self.tell(drag.over, content.falls(drag.at.unwrap_or_default()));
        let (source, over) = (drag.source, drag.over);
        *incoming = None;
        drop(incoming);
        let data = [over, 1, self.atoms.XdndActionCopy, 0, 0];
        self.say(source, source, self.atoms.XdndFinished, data);
        self.stop_following(source);
    }

    /// Ends the drag over the app, whose content it does not get.
    fn end_incoming(&self) {
        let Some(drag) = self.incoming.take() else {
            return;
        };
        self.stop_reading_drag();
        if drag.is_wanted() && drag.at.is_some() {
            self.tell(drag.over, InputEvent::FileHoverCancelled);
        }
        if drag.is_dropped {
            let answer = if drag.version >= VERSION { 0 } else { 1 };
            let data = [drag.over, answer, NONE, 0, 0];
            self.say(drag.source, drag.source, self.atoms.XdndFinished, data);
        }
        self.stop_following(drag.source);
    }

    fn stop_following(&self, window: Window) {
        let nothing = ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT);
        let _ = self.connection.change_window_attributes(window, &nothing);
    }

    /// Ends what the window `id`, which is gone, has to do with a drag.
    pub(super) fn forget_drags(&self, id: Window) {
        let incoming = self.incoming.borrow();
        let is_part = |drag: &Incoming| drag.source == id || drag.over == id;
        let ends = incoming.as_ref().is_some_and(is_part);
        drop(incoming);
        if ends {
            self.end_incoming();
        }
        let mut outgoing = self.outgoing.borrow_mut();
        let Some(drag) = outgoing.as_mut() else {
            return;
        };
        match drag.over {
            Over::Other(target) if target.window == id || target.to == id => {
                drag.over = Over::Nothing;
                if drag.dropped.is_some() {
                    drop(outgoing);
                    self.end_outgoing(None);
                }
            }
            Over::Own(window, _) if window == id => drag.over = Over::Nothing,
            _ => {}
        }
    }

    /// Runs `out`, which began in `window`, and returns whether it does. It does not
    /// without a press of the primary button that is still held.
    fn start_drag(&self, window: Window, out: &DragOut) -> bool {
        let started = self.try_drag(window, out);
        if let Err(why) = started
            && !self.excuses.borrow().contains(&why)
        {
            self.excuses.borrow_mut().push(why);
            warn(&format!("a drag stays in the app, because {why}"));
        }
        started.is_ok()
    }

    fn try_drag(&self, window: Window, out: &DragOut) -> Result<(), &'static str> {
        let press = self.press.get();
        let press = press.filter(|press| press.window == window && press.button == PRIMARY);
        let press = press.ok_or("no press of a button holds it")?;
        let types = types_of(&out.payload);
        if types.is_empty() {
            return Err("it has nothing that another app could take");
        }
        self.end_drag();
        let names = self.intern(types.iter().map(|(name, _)| name.as_str()));
        let content = names
            .iter()
            .copied()
            .zip(types.into_iter().map(|one| Offered::Bytes(one.1)));
        let selection = self.atoms.XdndSelection;
        if !self.offer(selection, content.collect(), None) {
            return Err("the window system did not take its content");
        }
        let mask = XIEventMask::MOTION | XIEventMask::BUTTON_RELEASE;
        let cursor = self.cursor(Some(Cursor::Default)).unwrap_or(NONE);
        let mode = GrabMode::ASYNC;
        let grab = self.connection.xinput_xi_grab_device(
            self.root,
            x11rb::CURRENT_TIME,
            cursor,
            press.device,
            mode,
            mode,
            xinput::GrabOwner::NO_OWNER,
            &[mask.into()],
        );
        let grab = grab.ok().and_then(|grab| grab.reply().ok());
        if grab.is_none_or(|grab| grab.status != GrabStatus::SUCCESS) {
            self.take_back(selection);
            return Err("another program holds the pointer");
        }
        if let Some(own) = self.exchange() {
            let (name, kind) = (self.atoms.XdndTypeList, AtomEnum::ATOM);
            let mode = PropMode::REPLACE;
            let _ = self
                .connection
                .change_property32(mode, own, name, kind, &names);
        }
        self.press.set(None);
        // The grab of the drag took the place of the one of a menu.
        self.grabbed.set(None);
        self.outgoing.replace(Some(Outgoing {
            device: press.device,
            types: names,
            actions: out.actions,
            at: press.at,
            time: self.time.get(),
            turns: false,
            is_moved: true,
            over: Over::Nothing,
            dropped: None,
            icon: None,
        }));
        Ok(())
    }

    /// Takes what the pointer does while it drags, and returns whether it does so.
    pub(super) fn hear_dragging(&self, event: &ButtonPressEvent) -> bool {
        let mut outgoing = self.outgoing.borrow_mut();
        let drag = outgoing.as_mut().filter(|drag| drag.dropped.is_none());
        // What the pointer did before it was grabbed still comes to the window.
        let Some(drag) = drag.filter(|drag| drag.device == event.deviceid) else {
            return event.event == self.root;
        };
        drag.at = (event.root_x >> 16, event.root_y >> 16);
        drag.time = event.time;
        drag.turns = event.mods.effective & SHIFT != 0;
        drag.is_moved = true;
        let falls = event.event_type == xinput::BUTTON_RELEASE_EVENT && event.detail == PRIMARY;
        drop(outgoing);
        if falls {
            self.follow_drag();
            self.drop_drag();
        }
        true
    }

    /// Looks what is under the pointer that drags, once it moved, and tells the program
    /// there and the app.
    pub(super) fn follow_drag(&self) {
        let mut outgoing = self.outgoing.borrow_mut();
        let Some(drag) = outgoing.as_mut().filter(|drag| drag.dropped.is_none()) else {
            return;
        };
        if !std::mem::take(&mut drag.is_moved) {
            return;
        }
        if let Some((icon, from)) = drag.icon {
            let place = ConfigureWindowAux::new()
                .x(drag.at.0.saturating_add(from.0))
                .y(drag.at.1.saturating_add(from.1));
            let _ = self.connection.configure_window(icon, &place);
        }
        let over = self.under(drag.at);
        let is_same = match (drag.over, over) {
            (Over::Other(before), Over::Other(now)) => before.window == now.window,
            (Over::Own(before, _), Over::Own(now, _)) => before == now,
            (before, now) => before == now,
        };
        if !is_same {
            self.leave(drag);
            drag.over = over;
            if let Over::Other(target) = over {
                self.enter(drag, target);
            }
        }
        match over {
            Over::Own(window, at) => {
                drag.over = over;
                self.tell_drag(Told::Over(Some((window, at))));
            }
            Over::Other(_) => {
                if let Over::Other(target) = &mut drag.over {
                    target.is_behind = true;
                }
                self.send_place(drag);
            }
            Over::Nothing => {}
        }
    }

    fn tell_drag(&self, told: Told) {
        self.told.borrow_mut().push(told);
    }

    /// Returns what takes drags at the place `at` of the desktop.
    fn under(&self, at: (i32, i32)) -> Over {
        let connection = &self.connection;
        let mut window = self.root;
        for _ in 0..DEPTH {
            if self.window(window).is_some() {
                let place =
                    connection.translate_coordinates(self.root, window, at.0 as i16, at.1 as i16);
                let place = place.ok().and_then(|place| place.reply().ok());
                return place.map_or(Over::Nothing, |place| {
                    Over::Own(window, (place.dst_x.into(), place.dst_y.into()))
                });
            }
            let asked =
                connection.translate_coordinates(self.root, window, at.0 as i16, at.1 as i16);
            if let Some(target) = self.target(window) {
                return Over::Other(target);
            }
            let below = asked.ok().and_then(|asked| asked.reply().ok());
            match below.map_or(NONE, |below| below.child) {
                NONE => return Over::Nothing,
                child => window = child,
            }
        }
        Over::Nothing
    }

    /// Returns `window` as a target, if it takes drags or another one does so for it.
    fn target(&self, window: Window) -> Option<Target> {
        let (aware, proxy) = (self.atoms.XdndAware, self.atoms.XdndProxy);
        let ask = |window: Window, name: Atom, kind: AtomEnum| {
            let sent = self
                .connection
                .get_property(false, window, name, kind, 0, 1);
            sent.ok()
        };
        let version = ask(window, aware, AtomEnum::ATOM);
        let other = ask(window, proxy, AtomEnum::WINDOW);
        let first = |sent: Option<x11rb::cookie::Cookie<'_, _, _>>| -> Option<u32> {
            let reply: x11rb::protocol::xproto::GetPropertyReply = sent?.reply().ok()?;
            reply.value32()?.next()
        };
        let own = first(version);
        let other = first(other).filter(|other| {
            // One that is gone leaves its number behind, so it has to name itself too.
            first(ask(*other, proxy, AtomEnum::WINDOW)) == Some(*other)
        });
        let version = match other {
            Some(other) => first(ask(other, aware, AtomEnum::ATOM)),
            None => own,
        };
        let version = version.filter(|version| *version >= OLDEST)?;
        Some(Target {
            window,
            to: other.unwrap_or(window),
            version: version.min(VERSION),
            waits: false,
            is_behind: true,
            action: None,
        })
    }

    fn enter(&self, drag: &Outgoing, target: Target) {
        let Some(own) = self.exchange() else {
            return;
        };
        let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        let _ = self.connection.change_window_attributes(target.to, &hears);
        let has_more = u32::from(drag.types.len() > 3);
        let kind = |at: usize| drag.types.get(at).copied().unwrap_or(NONE);
        let data = [
            own,
            target.version << 24 | has_more,
            kind(0),
            kind(1),
            kind(2),
        ];
        self.say(target.to, target.window, self.atoms.XdndEnter, data);
    }

    /// Tells the target where the pointer is, unless it has not answered yet.
    fn send_place(&self, drag: &mut Outgoing) {
        let (Some(own), Over::Other(target)) = (self.exchange(), &mut drag.over) else {
            return;
        };
        if target.waits || !target.is_behind {
            return;
        }
        target.waits = true;
        target.is_behind = false;
        let place = [drag.at.0, drag.at.1].map(|at| at.clamp(0, 0xffff) as u32);
        let (copies, moves) = (
            drag.actions.contains(DragAction::Copy),
            drag.actions.contains(DragAction::Move),
        );
        let action = if moves && (drag.turns || !copies) {
            self.atoms.XdndActionMove
        } else if copies {
            self.atoms.XdndActionCopy
        } else {
            self.atoms.XdndActionLink
        };
        let data = [own, 0, place[0] << 16 | place[1], drag.time, action];
        self.say(target.to, target.window, self.atoms.XdndPosition, data);
    }

    /// Leaves what the drag is over.
    fn leave(&self, drag: &mut Outgoing) {
        match drag.over {
            Over::Own(..) => self.tell_drag(Told::Over(None)),
            Over::Other(target) => {
                if let Some(own) = self.exchange() {
                    let data = [own, 0, 0, 0, 0];
                    self.say(target.to, target.window, self.atoms.XdndLeave, data);
                }
                self.stop_following(target.to);
            }
            Over::Nothing => {}
        }
        drag.over = Over::Nothing;
    }

    /// Returns what an answer calls `action`, if the app allows that.
    fn allowed(&self, drag: &Outgoing, action: Atom) -> Option<DragAction> {
        let action = if action == self.atoms.XdndActionMove {
            DragAction::Move
        } else if action == self.atoms.XdndActionLink {
            DragAction::Link
        } else {
            DragAction::Copy
        };
        drag.actions.contains(action).then_some(action)
    }

    fn hear_status(&self, data: [u32; 5]) {
        let mut outgoing = self.outgoing.borrow_mut();
        let Some(drag) = outgoing.as_mut() else {
            return;
        };
        let action = self.allowed(drag, data[4]).filter(|_| data[1] & 1 == 1);
        let Over::Other(target) = &mut drag.over else {
            return;
        };
        if target.window != data[0] {
            return;
        }
        target.waits = false;
        target.action = action;
        if drag.dropped.is_none() {
            self.send_place(drag);
        }
    }

    fn hear_finished(&self, data: [u32; 5]) {
        let outgoing = self.outgoing.borrow();
        let Some(drag) = outgoing.as_ref().filter(|drag| drag.dropped.is_some()) else {
            return;
        };
        let Over::Other(target) = drag.over else {
            return;
        };
        if target.window != data[0] {
            return;
        }
        let action = if target.version < VERSION {
            target.action
        } else {
            self.allowed(drag, data[2]).filter(|_| data[1] & 1 == 1)
        };
        drop(outgoing);
        self.end_outgoing(action);
    }

    /// Lets the drag fall where it is.
    fn drop_drag(&self) {
        let mut outgoing = self.outgoing.borrow_mut();
        let Some(drag) = outgoing.as_mut() else {
            return;
        };
        self.let_pointer_go(drag);
        match drag.over {
            Over::Own(window, at) => {
                drag.over = Over::Nothing;
                drag.dropped = Some(Instant::now());
                drop(outgoing);
                self.tell_drag(Told::Dropped(window, at));
                self.clear_outgoing();
            }
            Over::Other(target) if target.action.is_some() => {
                if let Some(own) = self.exchange() {
                    let data = [own, 0, drag.time, 0, 0];
                    self.say(target.to, target.window, self.atoms.XdndDrop, data);
                }
                drag.dropped = Some(Instant::now());
            }
            _ => {
                self.leave(drag);
                drop(outgoing);
                self.end_outgoing(None);
            }
        }
    }

    /// Ends the grab of the pointer and the picture beside it.
    fn let_pointer_go(&self, drag: &mut Outgoing) {
        let connection = &self.connection;
        // The next press goes to a window again only once the server knows.
        let ungrab = connection.xinput_xi_ungrab_device(x11rb::CURRENT_TIME, drag.device);
        let _ = ungrab.map(|ungrab| ungrab.check());
        self.follow_menus();
        if let Some((icon, _)) = drag.icon.take() {
            let _ = connection.destroy_window(icon);
        }
    }

    /// Tells the app that its drag is over, with what another program did with it.
    fn end_outgoing(&self, action: Option<DragAction>) {
        self.tell_drag(Told::Ended(action));
        self.clear_outgoing();
    }

    fn clear_outgoing(&self) {
        let Some(mut drag) = self.outgoing.take() else {
            return;
        };
        if drag.dropped.is_none() {
            self.leave(&mut drag);
        } else if let Over::Other(target) = drag.over {
            self.stop_following(target.to);
        }
        if drag.dropped.is_none() {
            self.let_pointer_go(&mut drag);
        }
        self.take_back(self.atoms.XdndSelection);
    }

    /// Ends the drag of the app, unless it is over. The app knows of that.
    pub(super) fn end_drag(&self) {
        let is_held = |drag: &Outgoing| drag.dropped.is_none();
        if self.outgoing.borrow().as_ref().is_some_and(is_held) {
            self.clear_outgoing();
        }
    }

    /// Returns when the program where a drag fell has to be done with it.
    pub(super) fn next_drop(&self) -> Option<Instant> {
        let outgoing = self.outgoing.borrow();
        let dropped = outgoing.as_ref()?.dropped?;
        Some(dropped + SEND_STALL + READ_TIMEOUT)
    }

    /// Ends a drop that nobody finishes, and lets one go on whose content still goes out.
    pub(super) fn end_late_drop(&self) {
        let now = Instant::now();
        if self.next_drop().is_none_or(|next| next > now) {
            return;
        }
        if self.is_sending() {
            if let Some(drag) = self.outgoing.borrow_mut().as_mut() {
                drag.dropped = Some(now);
            }
        } else {
            self.end_outgoing(None);
        }
    }

    /// Takes what the app has to hear about its own drag, with places in the logical
    /// pixels of its windows.
    pub(super) fn drag_news(&self, surface: impl Fn(Window) -> Option<SurfaceId>) -> Vec<DragNews> {
        let place = |(window, at): (Window, (i32, i32))| {
            let scale = self.window(window)?.scale();
            let at = Point {
                x: at.0 as f32 / scale,
                y: at.1 as f32 / scale,
            };
            Some((surface(window)?, at))
        };
        let told = self.told.take().into_iter();
        told.map(|told| match told {
            Told::Over(at) => DragNews::Over(at.and_then(place)),
            Told::Dropped(window, at) => match place((window, at)) {
                Some((surface, at)) => DragNews::Dropped(surface, at),
                None => DragNews::Ended(None),
            },
            Told::Ended(action) => DragNews::Ended(action),
        })
        .collect()
    }

    /// Shows `icon` beside the pointer for as long as the drag goes on.
    fn show_drag(&self, icon: &DragIcon) {
        let mut outgoing = self.outgoing.borrow_mut();
        let Some(drag) = outgoing.as_mut().filter(|drag| drag.icon.is_none()) else {
            return;
        };
        let scale = icon.scale as i32;
        let from = (icon.at.0 * scale, icon.at.1 * scale);
        let at = (drag.at.0 + from.0, drag.at.1 + from.1);
        match self.open_icon(icon, at) {
            Ok(window) => drag.icon = Some((window, from)),
            Err(_) => warn("the preview of a drag could not be shown"),
        }
    }

    /// Opens a window at `at` that shows `icon` and that the pointer does not see.
    fn open_icon(
        &self,
        icon: &DragIcon,
        at: (i32, i32),
    ) -> Result<Window, x11rb::errors::ReplyOrIdError> {
        let connection = &self.connection;
        let clear = self.translucent.filter(|_| self.composited.get());
        let look = clear.unwrap_or(self.look);
        let [window, pixels, gc, colors] = [(); 4].map(|()| connection.generate_id());
        let (window, pixels, gc, colors) = (window?, pixels?, gc?, colors?);
        let (width, height) = (icon.size.0 as u16, icon.size.1 as u16);
        connection.create_pixmap(look.depth, pixels, self.root, width, height)?;
        connection.create_gc(gc, pixels, &CreateGCAux::new())?;
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: icon.size.0,
            height: icon.size.1,
        };
        put_strips(self, &look, (pixels, gc), &icon.pixels, icon.size.0, whole);
        connection.create_colormap(ColormapAlloc::NONE, colors, self.root, look.visual)?;
        let looks = CreateWindowAux::new()
            .override_redirect(1)
            .border_pixel(0)
            .colormap(colors)
            .background_pixmap(pixels);
        connection.create_window(
            look.depth,
            window,
            self.root,
            at.0 as i16,
            at.1 as i16,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            look.visual,
            &looks,
        )?;
        let kind = [self.atoms._NET_WM_WINDOW_TYPE_DND];
        let (name, mode) = (self.atoms._NET_WM_WINDOW_TYPE, PropMode::REPLACE);
        connection.change_property32(mode, window, name, AtomEnum::ATOM, &kind)?;
        if self.shapes {
            let (set, order) = (shape::SO::SET, ClipOrdering::UNSORTED);
            let input = shape::SK::INPUT;
            connection.shape_rectangles(set, input, order, window, 0, 0, &[])?;
            if clear.is_none() {
                let bounding = shape::SK::BOUNDING;
                let solid = solid_runs(&icon.pixels, icon.size.0 as usize);
                connection.shape_rectangles(set, bounding, order, window, 0, 0, &solid)?;
            }
        }
        connection.map_window(window)?;
        connection.free_gc(gc)?;
        connection.free_pixmap(pixels)?;
        connection.free_colormap(colors)?;
        Ok(window)
    }
}

/// Returns the parts of a picture with rows of `width` pixels that somebody sees where
/// nothing shows through a window.
fn solid_runs(pixels: &[u32], width: usize) -> Vec<Rectangle> {
    let mut runs = Vec::new();
    for (y, row) in pixels.chunks(width.max(1)).enumerate() {
        let mut x = 0;
        for run in row.chunk_by(|one, next| one >> 31 == next >> 31) {
            if run[0] >> 31 == 1 {
                runs.push(Rectangle {
                    x: x as i16,
                    y: y as i16,
                    width: run.len() as u16,
                    height: 1,
                });
            }
            x += run.len();
        }
    }
    runs
}

impl super::X11Window {
    /// Runs `out`, which began in the window, and returns whether it does.
    pub(crate) fn start_drag(&self, out: &DragOut) -> bool {
        let window = self.0.id();
        window.is_some_and(|window| self.0.shell.start_drag(window, out))
    }

    /// Shows `icon` beside the pointer that drags.
    pub(crate) fn show_drag(&self, icon: &DragIcon) {
        self.0.shell.show_drag(icon);
    }

    /// Ends the drag of the app, unless it is over.
    pub(crate) fn end_drag(&self) {
        self.0.shell.end_drag();
    }
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod tests;
