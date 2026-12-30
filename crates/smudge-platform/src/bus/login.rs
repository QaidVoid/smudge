//! The part of the login manager's interface that hands a program the devices of its seat.
//!
//! A call waits for its answer, because nothing can show before a card is there. What the
//! login manager tells meanwhile is kept in order for [`Login::hear`].

use std::collections::VecDeque;
use std::fmt;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::SocketAddr;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, Timespec, poll};

use super::connection::{BUS, Connection, system};
use super::watch;
use super::wire::{CALL, ERROR, Head, In, Message, Out, RETURN, SIGNAL};

const LOGIN: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const SEAT: &str = "org.freedesktop.login1.Seat";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// How long the login manager may take for an answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// A device by its major and its minor number.
pub(crate) type Number = (u32, u32);

/// Why a device pauses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pause {
    /// It is about to, once this side says that it is done with it.
    Asked,
    /// It did already.
    Forced,
    /// It is not there any more.
    Gone,
}

/// What the login manager tells by itself.
#[derive(Debug)]
pub(crate) enum News {
    Paused(Number, Pause),
    /// The device goes on, behind this descriptor.
    Resumed(Number, OwnedFd),
}

/// Why a call has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The bus is gone, or what it sends makes no sense.
    Lost,
    /// The login manager says no, in its words.
    Said(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Lost => f.write_str("the login manager does not answer"),
            Refusal::Said(text) => f.write_str(text),
        }
    }
}

/// The answer to a call.
struct Answer {
    signature: String,
    body: Vec<u8>,
    big: bool,
    files: Vec<OwnedFd>,
}

impl Answer {
    /// Reads the body, if it has the types of `signature`.
    fn body(&self, signature: &str) -> Result<In<'_>, Refusal> {
        let body = In::new(&self.body, self.big);
        (self.signature == signature)
            .then_some(body)
            .ok_or(Refusal::Lost)
    }
}

/// The session of this program at the login manager.
pub(crate) struct Login {
    bus: Connection,
    /// The name that the login manager has on the bus while it runs.
    owner: String,
    /// The objects of the session and of its seat.
    pub(crate) session: String,
    seat_path: String,
    /// The name of the seat.
    pub(crate) seat: String,
    news: VecDeque<News>,
    /// The call that switches the terminal, whose answer only matters when it is a no.
    switches: Option<u32>,
    lost: bool,
}

impl Login {
    /// Returns where the system bus is that the environment names.
    pub(crate) fn sockets() -> Vec<SocketAddr> {
        system(std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok().as_deref())
    }

    /// Finds the session of this program, or the known one at the object `session`.
    /// Returns `None` without a login manager, and where the session has no seat.
    pub(crate) fn open(sockets: &[SocketAddr], session: Option<&str>) -> Option<Login> {
        let mut login = Login {
            bus: Connection::open_system(sockets)?,
            owner: String::new(),
            session: String::new(),
            seat_path: String::new(),
            seat: String::new(),
            news: VecDeque::new(),
            switches: None,
            lost: false,
        };
        login.session = match session {
            Some(session) => session.to_owned(),
            None => login.find()?,
        };
        let mut body = Out::default();
        body.str(LOGIN);
        let owner = login.bus.call_bus("GetNameOwner", "s", body);
        login.owner = login.wait(owner).ok()?.body("s").ok()?.str()?.to_owned();
        for rule in [
            format!("type='signal',sender='{LOGIN}',interface='{SESSION}'"),
            format!("type='signal',sender='{BUS}',member='NameOwnerChanged',arg0='{LOGIN}'"),
        ] {
            login.bus.follow(&rule);
        }
        let seat = login.property("Seat").ok()?;
        let mut body = seat.body("v").ok()?;
        if body.signature()? != "(so)" {
            return None;
        }
        body.align(8);
        login.seat = body.str()?.to_owned();
        login.seat_path = body.str()?.to_owned();
        (!login.seat.is_empty()).then_some(login)
    }

    /// Asks for the session of this process, by its number and then by the name in the
    /// environment.
    fn find(&mut self) -> Option<String> {
        let mut body = Out::default();
        body.u32(std::process::id());
        let by_process = self.manager("GetSessionByPID", "u", &body);
        let found = by_process.or_else(|refusal| {
            let name = std::env::var("XDG_SESSION_ID").map_err(|_| refusal)?;
            let mut body = Out::default();
            body.str(&name);
            self.manager("GetSession", "s", &body)
        });
        Some(found.ok()?.body("o").ok()?.str()?.to_owned())
    }

    fn manager(&mut self, member: &str, signature: &str, body: &Out) -> Result<Answer, Refusal> {
        let head = Head {
            path: MANAGER_PATH,
            interface: MANAGER,
            member,
            signature,
            ..Head::default()
        };
        self.call(head, body)
    }

    fn of_session(&mut self, member: &str, signature: &str, body: &Out) -> Result<Answer, Refusal> {
        let path = self.session.clone();
        let head = Head {
            path: &path,
            interface: SESSION,
            member,
            signature,
            ..Head::default()
        };
        self.call(head, body)
    }

    fn property(&mut self, name: &str) -> Result<Answer, Refusal> {
        let path = self.session.clone();
        let mut body = Out::default();
        body.str(SESSION);
        body.str(name);
        let head = Head {
            path: &path,
            interface: PROPERTIES,
            member: "Get",
            signature: "ss",
            ..Head::default()
        };
        self.call(head, &body)
    }

    /// Returns whether the session is the one that shows now.
    pub(crate) fn is_active(&mut self) -> bool {
        let answer = self.property("Active");
        let read = |answer: Answer| {
            let mut body = answer.body("v").ok()?;
            (body.signature()? == "b").then_some(())?;
            body.u32()
        };
        answer.ok().and_then(read) == Some(1)
    }

    /// Becomes the one that has the devices of the session.
    ///
    /// # Errors
    ///
    /// Returns the refusal, such as while another program has them.
    pub(crate) fn take_control(&mut self) -> Result<(), Refusal> {
        let mut body = Out::default();
        body.u32(0);
        self.of_session("TakeControl", "b", &body).map(drop)
    }

    /// Gives the session back, and with it all devices and the terminal.
    pub(crate) fn release_control(&mut self) {
        let _ = self.of_session("ReleaseControl", "", &Out::default());
    }

    /// Takes a device. It has no descriptor yet while it is paused.
    ///
    /// # Errors
    ///
    /// Returns the refusal, such as for a device of another seat.
    pub(crate) fn take(&mut self, number: Number) -> Result<Option<OwnedFd>, Refusal> {
        let mut answer = self.of_session("TakeDevice", "uu", &numbers(number))?;
        let mut body = answer.body("hb")?;
        let (at, paused) = (body.u32(), body.u32());
        let at = at.map(|at| at as usize);
        let file = at.filter(|at| *at < answer.files.len());
        let file = file.map(|at| answer.files.swap_remove(at));
        match (file, paused) {
            (Some(file), Some(0)) => Ok(Some(file)),
            (Some(_), Some(_)) => Ok(None),
            _ => Err(Refusal::Lost),
        }
    }

    /// Gives a device back.
    pub(crate) fn release(&mut self, number: Number) {
        self.tell("ReleaseDevice", number);
    }

    /// Says that this side is done with a device that is about to pause.
    pub(crate) fn has_paused(&mut self, number: Number) {
        self.tell("PauseDeviceComplete", number);
    }

    /// Calls `member` with a device, without a look at the answer.
    fn tell(&mut self, member: &str, number: Number) {
        let path = self.session.clone();
        let head = Head {
            kind: CALL,
            path: &path,
            interface: SESSION,
            member,
            to: LOGIN,
            signature: "uu",
            ..Head::default()
        };
        self.bus.send(head, &numbers(number));
        self.flush();
    }

    /// Asks for the terminal of that number.
    pub(crate) fn switch_to(&mut self, terminal: u32) {
        let path = self.seat_path.clone();
        let mut body = Out::default();
        body.u32(terminal);
        let head = Head {
            kind: CALL,
            path: &path,
            interface: SEAT,
            member: "SwitchTo",
            to: LOGIN,
            signature: "u",
            ..Head::default()
        };
        self.switches = Some(self.bus.send(head, &body));
        self.flush();
    }

    fn call(&mut self, head: Head<'_>, body: &Out) -> Result<Answer, Refusal> {
        let head = Head {
            kind: CALL,
            to: LOGIN,
            ..head
        };
        let serial = self.bus.send(head, body);
        self.wait(serial)
    }

    fn wait(&mut self, serial: u32) -> Result<Answer, Refusal> {
        let until = Instant::now() + PATIENCE;
        loop {
            self.flush();
            if self.lost {
                return Err(Refusal::Lost);
            }
            let left = until.saturating_duration_since(Instant::now());
            let wait = Timespec::try_from(left).unwrap_or_default();
            let slept = poll(&mut [self.watch()], Some(&wait));
            if left.is_zero() || !matches!(slept, Ok(_) | Err(rustix::io::Errno::INTR)) {
                self.lost = true;
                return Err(Refusal::Lost);
            }
            if let Some(answer) = self.read(Some(serial)) {
                return answer;
            }
        }
    }

    fn flush(&mut self) {
        self.lost |= !self.bus.flush();
    }

    /// Returns what to sleep on until there is news.
    pub(crate) fn watch(&self) -> PollFd<'_> {
        watch(Some(&self.bus), self.bus.as_fd())
    }

    /// Takes in what arrived, for [`Login::hear`].
    pub(crate) fn listen(&mut self) {
        self.flush();
        self.read(None);
    }

    /// Returns what the login manager told next.
    ///
    /// # Errors
    ///
    /// Returns an error once the login manager is gone, and with it everything that it
    /// gave.
    pub(crate) fn hear(&mut self) -> Result<Option<News>, Refusal> {
        if self.lost {
            return Err(Refusal::Lost);
        }
        Ok(self.news.pop_front())
    }

    /// Reads what arrived, and returns the answer to the call `wanted` if it is there.
    fn read(&mut self, wanted: Option<u32>) -> Option<Result<Answer, Refusal>> {
        let open = self.bus.receive();
        let mut found = None;
        let (owner, session) = (&self.owner, &self.session);
        let (news, switches) = (&mut self.news, &mut self.switches);
        let mut replaced = false;
        let whole = self.bus.each(|bus, message| match message.kind {
            RETURN if Some(message.answers) == wanted => {
                found = Some(Ok(Answer {
                    signature: message.signature.to_owned(),
                    body: message.bytes.to_vec(),
                    big: message.big,
                    files: std::mem::take(&mut bus.held),
                }));
            }
            ERROR if Some(message.answers) == wanted => {
                found = Some(Err(Refusal::Said(words(message))));
            }
            ERROR if switches.take_if(|call| *call == message.answers).is_some() => {
                let text = format!("the terminal cannot be switched: {}", words(message));
                smudge_core::diagnostics::warn(&text);
            }
            SIGNAL if message.sender == BUS => {
                replaced |= message.member == "NameOwnerChanged";
            }
            SIGNAL if message.sender == owner && message.path == session => {
                news.extend(told(message, &mut bus.held));
            }
            _ => {}
        });
        self.lost |= !open || !whole || replaced;
        found
    }
}

fn numbers((major, minor): Number) -> Out {
    let mut body = Out::default();
    body.u32(major);
    body.u32(minor);
    body
}

/// Returns what an error says.
fn words(message: &Message<'_>) -> String {
    let text = message
        .signature
        .starts_with('s')
        .then(|| message.body().str());
    text.flatten().unwrap_or("it was refused").to_owned()
}

/// Reads what a signal of the session tells, with the descriptors that came with it.
fn told(message: &Message<'_>, files: &mut Vec<OwnedFd>) -> Option<News> {
    let mut body = message.body();
    let mut number = || Some((body.u32()?, body.u32()?));
    match (message.member, message.signature) {
        ("PauseDevice", "uus") => {
            let number = number()?;
            let why = match body.str()? {
                "pause" => Pause::Asked,
                "gone" => Pause::Gone,
                _ => Pause::Forced,
            };
            Some(News::Paused(number, why))
        }
        ("ResumeDevice", "uuh") => {
            let number = number()?;
            let at = body.u32()? as usize;
            (at < files.len()).then(|| News::Resumed(number, files.swap_remove(at)))
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "login_tests/fake.rs"]
pub(crate) mod fake;

#[cfg(test)]
#[path = "login_tests.rs"]
mod tests;
