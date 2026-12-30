//! Who hands out the devices of the seat, and what becomes of an app when they come, pause
//! and go.
//!
//! The login manager does when there is one. It takes them away while another terminal
//! shows, which each device hears on its own, and gives new descriptors afterwards.
//! Without it the devices are opened where they are, which takes the permission for them.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::SocketAddr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rustix::net::netlink::{KOBJECT_UEVENT, SocketAddrNetlink};
use rustix::net::{AddressFamily, RecvFlags, SocketFlags, SocketType, bind, recv, socket_with};
use smudge_core::diagnostics::warn;

use super::device::{Card, KernelCard};
use super::input::{KernelSource, Source};
use super::nodes::{Machine, Node};
use super::{Kiosk, Open, outputs};
use crate::backend::ExternalEvent;
use crate::bus::login::{Login, News, Number, Pause};
use crate::error::{BackendError, PlatformError};

/// How long the first wait for a login manager is that went away, and the longest one.
const FIRST_WAIT: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(8);

/// The groups that hear of devices from the kernel and, once it has set them up, from the
/// device manager.
const KERNEL_NEWS: u32 = 1;
const MANAGER_NEWS: u32 = 2;

/// Makes something of a descriptor.
pub(super) type Make<T> = fn(OwnedFd) -> io::Result<T>;

/// The way to the devices.
enum Way {
    /// The app opens them itself.
    Direct,
    Login(Box<Login>),
    /// The login manager went away, and is asked again then, or after twice that wait.
    Lost(Instant, Duration),
}

/// The devices of a seat, and the way to them.
pub(super) struct Seat {
    pub(super) machine: Machine,
    way: Way,
    /// Where the login manager is, and the session at it.
    sockets: Vec<SocketAddr>,
    session: String,
    /// Tells that devices came or went.
    pub(super) changes: Option<OwnedFd>,
    pub(super) card: Make<Rc<dyn Card>>,
    pub(super) source: Make<Box<dyn Source>>,
    /// The input devices that could not be taken, which one warning is enough for.
    refused: Vec<Number>,
}

/// A card that is taken.
pub(super) struct TakenCard {
    pub(super) node: Node,
    /// The card, unless it is paused.
    pub(super) card: Option<Rc<dyn Card>>,
}

/// Fails inside of a desktop, whose display and input the app must not touch.
pub(super) fn leave_desktops_alone(
    variable: impl Fn(&str) -> Option<String>,
) -> Result<(), PlatformError> {
    let set = |name: &&str| variable(name).is_some_and(|value| !value.is_empty());
    let Some(name) = ["WAYLAND_DISPLAY", "DISPLAY"].into_iter().find(set) else {
        return Ok(());
    };
    Err(wrong(format!(
        "a desktop runs here, which {name} names: start the app from a text terminal instead"
    )))
}

fn wrong(text: String) -> PlatformError {
    BackendError::new("the display could not be taken", text).into()
}

impl Seat {
    /// Finds the seat of this program, and takes its devices from the login manager if
    /// that knows this program.
    pub(super) fn open() -> Result<Seat, PlatformError> {
        Seat::at(
            Machine::here(),
            Login::sockets(),
            KERNEL_CARD,
            KERNEL_SOURCE,
        )
    }

    /// Does the same for `machine` with the login manager at `sockets`.
    pub(super) fn at(
        machine: Machine,
        sockets: Vec<SocketAddr>,
        card: Make<Rc<dyn Card>>,
        source: Make<Box<dyn Source>>,
    ) -> Result<Seat, PlatformError> {
        let mut seat = Seat {
            machine,
            way: Way::Direct,
            sockets,
            session: String::new(),
            changes: None,
            card,
            source,
            refused: Vec::new(),
        };
        if let Some(mut login) = Login::open(&seat.sockets, None) {
            seat.machine.seat.clone_from(&login.seat);
            if login.is_active() {
                seat.is_free()?;
            }
            let taken = login.take_control();
            taken.map_err(|refusal| wrong(format!("the login manager refuses it: {refusal}")))?;
            seat.session.clone_from(&login.session);
            seat.way = Way::Login(Box::new(login));
        }
        let groups = match seat.way {
            Way::Direct => KERNEL_NEWS | MANAGER_NEWS,
            _ => MANAGER_NEWS,
        };
        seat.changes = changes(groups).ok();
        Ok(seat)
    }

    /// Fails while another program shows something on a card of the seat. The session is
    /// the one that shows, so that program is part of it, and would lose its terminal.
    fn is_free(&self) -> Result<(), PlatformError> {
        for node in self.machine.cards(None) {
            let card = node.open().and_then(self.card);
            if card.is_ok_and(|card| card.take_control().is_err()) {
                return Err(wrong(format!(
                    "another program shows something on {}: start the app from a text terminal \
                     of its own",
                    node.path.display()
                )));
            }
        }
        Ok(())
    }

    /// Takes the device of `node`. It has no descriptor yet while it is paused.
    fn take(&mut self, node: &Node) -> io::Result<Option<OwnedFd>> {
        match &mut self.way {
            Way::Direct => node.open().map(Some),
            Way::Login(login) => {
                let taken = login.take(node.number);
                taken.map_err(|refusal| io::Error::other(refusal.to_string()))
            }
            Way::Lost(..) => Err(io::ErrorKind::NotConnected.into()),
        }
    }

    fn give_back(&mut self, node: &Node) {
        if let Way::Login(login) = &mut self.way {
            login.release(node.number);
        }
    }

    /// Takes the first card of the seat that can show something.
    pub(super) fn take_card(
        &mut self,
        connector: Option<&str>,
    ) -> Result<TakenCard, PlatformError> {
        let mut reasons = Vec::new();
        for node in self.machine.cards(connector) {
            let taken = self.take(&node);
            let card = match taken {
                Ok(None) => return Ok(TakenCard { node, card: None }),
                Ok(Some(file)) => {
                    let card = (self.card)(file).and_then(|card| match self.way {
                        Way::Direct => card.take_control().map(|()| card),
                        _ => Ok(card),
                    });
                    if card.is_err() {
                        self.give_back(&node);
                    }
                    card
                }
                Err(error) => Err(error),
            };
            match card {
                Ok(card) => {
                    let card = Some(card);
                    return Ok(TakenCard { node, card });
                }
                Err(error) => reasons.push(format!("{}: {error}", node.path.display())),
            }
        }
        if reasons.is_empty() {
            reasons.push(format!("{} has none", self.machine.seat));
        }
        let mut reasons = reasons.join(", ");
        if let Way::Direct = self.way {
            reasons += ", and no login manager knows this program";
        }
        Err(BackendError::new("no graphics card could be taken", reasons).into())
    }

    /// Opens an input device behind `file`. Without a login manager the terminal hears the
    /// keys as well, unless the app keeps them.
    fn open_source(&self, file: OwnedFd) -> io::Result<Box<dyn Source>> {
        let mut source = (self.source)(file)?;
        if let Way::Direct = self.way {
            source.grab()?;
        }
        Ok(source)
    }

    /// Returns what tells that devices came or went.
    pub(super) fn changes(&self) -> Option<BorrowedFd<'_>> {
        self.changes.as_ref().map(AsFd::as_fd)
    }

    /// Reads what [`Seat::changes`] has. Returns whether it is about a card or an input
    /// device.
    pub(super) fn has_changed(&self) -> bool {
        let Some(changes) = &self.changes else {
            return false;
        };
        let mut matters = false;
        let mut text = [0; 8192];
        loop {
            match recv(changes, &mut text, RecvFlags::DONTWAIT) {
                Ok((length, _)) => {
                    let mut lines = text[..length].split(|byte| *byte == 0);
                    matters |=
                        lines.any(|line| matches!(line, b"SUBSYSTEM=drm" | b"SUBSYSTEM=input"));
                }
                Err(rustix::io::Errno::INTR) => {}
                Err(rustix::io::Errno::NOBUFS) => matters = true,
                Err(_) => return matters,
            }
        }
    }

    /// Returns the login manager, if there is one now.
    pub(super) fn login(&mut self) -> Option<&mut Login> {
        match &mut self.way {
            Way::Login(login) => Some(login),
            _ => None,
        }
    }

    pub(super) fn watch(&self) -> Option<rustix::event::PollFd<'_>> {
        match &self.way {
            Way::Login(login) => Some(login.watch()),
            _ => None,
        }
    }

    /// Returns when the login manager is asked again, if it is gone.
    pub(super) fn again(&self) -> Option<Instant> {
        match self.way {
            Way::Lost(at, _) => Some(at),
            _ => None,
        }
    }

    /// Asks for a login manager that went away. Returns whether it is there again and gives
    /// the session back.
    fn reconnect(&mut self) -> bool {
        let Way::Lost(_, wait) = self.way else {
            return false;
        };
        let back = Login::open(&self.sockets, Some(&self.session));
        let refusal = match back.map(|mut login| login.take_control().map(|()| login)) {
            Some(Ok(login)) => {
                self.way = Way::Login(Box::new(login));
                return true;
            }
            Some(Err(refusal)) => Some(refusal),
            None => None,
        };
        if let Some(refusal) = refusal
            && wait == FIRST_WAIT
        {
            warn(&format!("the login manager keeps the devices: {refusal}"));
        }
        let next = (wait * 2).min(LONGEST_WAIT);
        self.way = Way::Lost(Instant::now() + next, next);
        false
    }
}

const KERNEL_CARD: Make<Rc<dyn Card>> = |file| Ok(Rc::new(KernelCard::new(file)?));
const KERNEL_SOURCE: Make<Box<dyn Source>> = |file| Ok(Box::new(KernelSource::new(file)?));

/// Listens to what the kernel and the device manager tell of devices. Any program can send
/// something here, so all of it only makes the app look what is there.
fn changes(groups: u32) -> rustix::io::Result<OwnedFd> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let family = AddressFamily::NETLINK;
    let socket = socket_with(family, SocketType::DGRAM, flags, Some(KOBJECT_UEVENT))?;
    bind(&socket, &SocketAddrNetlink::new(0, groups))?;
    Ok(socket)
}

impl Kiosk {
    /// Follows the login manager: takes in what it told, and finds it again after it was
    /// gone.
    pub(super) fn follow_seat(&mut self) {
        while let Some(login) = self.seat.login() {
            match login.hear() {
                Ok(Some(News::Paused(number, why))) => self.pause(number, why),
                Ok(Some(News::Resumed(number, file))) => self.resume(number, file),
                Ok(None) => break,
                Err(_) => {
                    warn("the login manager is gone, and the app shows nothing until it is back");
                    self.pause_all();
                    self.seat.way = Way::Lost(Instant::now() + FIRST_WAIT, FIRST_WAIT);
                }
            }
        }
        if self.seat.again().is_some_and(|at| at <= Instant::now()) && self.seat.reconnect() {
            self.take_again();
        }
        if let Some(terminal) = self.inputs.terminal.take()
            && let Some(login) = self.seat.login()
        {
            login.switch_to(terminal);
        }
    }

    fn pause(&mut self, number: Number, why: Pause) {
        if self
            .card_node
            .as_ref()
            .is_some_and(|node| node.number == number)
        {
            if let (Pause::Asked, Some(card)) = (why, &self.card) {
                card.drop_control();
            }
            self.drop_card();
            if why == Pause::Gone {
                self.card_node = None;
                self.look();
            }
        } else if why == Pause::Gone {
            self.drop_input(number);
        } else {
            self.pause_input(number);
        }
        if why == Pause::Asked
            && let Some(login) = self.seat.login()
        {
            login.has_paused(number);
        }
    }

    fn pause_all(&mut self) {
        self.drop_card();
        let numbers: Vec<Number> = self.devices.iter().map(|open| open.node.number).collect();
        for number in numbers {
            self.pause_input(number);
        }
    }

    fn resume(&mut self, number: Number, file: OwnedFd) {
        if self
            .card_node
            .as_ref()
            .is_some_and(|node| node.number == number)
        {
            match (self.seat.card)(file) {
                Ok(card) => self.use_card(card),
                Err(error) => warn(&format!("the graphics card does not go on: {error}")),
            }
        } else if let Some(at) = self.device(number) {
            match self.seat.open_source(file) {
                Ok(source) => self.devices[at].go_on(source),
                Err(error) => warn(&format!("an input device does not go on: {error}")),
            }
        } else {
            warn("the login manager gives back a device that is gone");
        }
    }

    pub(super) fn device(&self, number: Number) -> Option<usize> {
        let mut devices = self.devices.iter();
        devices.position(|open| open.node.number == number)
    }

    /// Shows the app on `card` from now on, whose descriptor nothing was drawn with.
    fn use_card(&mut self, card: Rc<dyn Card>) {
        self.drop_card();
        self.card = Some(card);
        self.look_at_monitors();
    }

    /// Takes the devices again that the login manager gave before it went away.
    fn take_again(&mut self) {
        if let Some(node) = self.card_node.take() {
            match self.seat.take(&node) {
                Ok(file) => {
                    let number = node.number;
                    self.card_node = Some(node);
                    if let Some(file) = file {
                        self.resume(number, file);
                    }
                }
                Err(error) => warn(&format!("{} is gone: {error}", node.path.display())),
            }
        }
        for open in std::mem::take(&mut self.devices) {
            self.take_input(open.node);
        }
        self.look();
    }

    fn take_input(&mut self, node: Node) {
        let source = match self.seat.take(&node) {
            Ok(None) => Ok(None),
            Ok(Some(file)) => self.seat.open_source(file).map(Some).inspect_err(|_| {
                self.seat.give_back(&node);
            }),
            Err(error) => Err(error),
        };
        match source {
            Ok(source) => {
                self.seat.refused.retain(|number| *number != node.number);
                self.devices.push(Open::new(node, source));
            }
            Err(error) if !self.seat.refused.contains(&node.number) => {
                warn(&format!("{} is left out: {error}", node.path.display()));
                self.seat.refused.push(node.number);
            }
            Err(_) => {}
        }
    }

    /// Looks which devices and monitors are there, and takes or leaves what changed.
    pub(super) fn look(&mut self) {
        if self.seat.again().is_some() {
            return;
        }
        let nodes = self.seat.machine.inputs();
        let is_there = |number: &Number| nodes.iter().any(|node| node.number == *number);
        self.seat.refused.retain(is_there);
        let numbers = self.devices.iter().map(|open| open.node.number);
        let gone: Vec<Number> = numbers.filter(|number| !is_there(number)).collect();
        for number in gone {
            self.drop_input(number);
        }
        for node in nodes {
            if self.device(node.number).is_none() {
                self.take_input(node);
            }
        }
        if self.card_node.is_none()
            && let Ok(taken) = self.seat.take_card(self.connector.as_deref())
        {
            self.card_node = Some(taken.node);
            self.card = taken.card;
        }
        self.look_at_monitors();
    }

    /// Looks which monitors the card has, if it does not pause, and shows the app on the
    /// one that it is for.
    pub(super) fn look_at_monitors(&mut self) {
        let Some(card) = self.card.clone() else {
            return;
        };
        let monitors = match card.monitors() {
            Ok(monitors) => monitors,
            Err(error) => return warn(&format!("the graphics card tells no monitors: {error}")),
        };
        let now = outputs(&monitors, &self.outputs, self.mode, self.scale);
        if now != self.outputs {
            self.outputs.clone_from(&now);
            self.driver.app().set_outputs(now);
        }
        let wanted = self.wanted_of(&monitors);
        let shown = self.shown.as_ref().map(|shown| &shown.monitor);
        if shown.is_none() || shown != wanted {
            if self.shown.take().is_some() {
                self.driver.event(ExternalEvent::SurfaceLost);
            }
            self.show(&monitors);
        }
    }
}

#[cfg(test)]
#[path = "seat_tests.rs"]
mod tests;
