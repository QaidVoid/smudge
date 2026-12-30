//! The notifications of the app on the notification server of the desktop.

use std::sync::Arc;

use super::connection::{BUS, Connection};
use super::wire::{CALL, ERROR, Head, Message, Out, RETURN, SIGNAL};
use super::{NewNotices, Notify};
use crate::notify::system::{Answer, Clicks};
use crate::notify::{Capabilities, Click, Notification, NotifyError};

const SERVER: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// The name that a click on the notification itself has among the actions.
const DEFAULT: &str = "default";

pub(crate) enum Wish {
    Send(Notification, Arc<Clicks>, Answer<()>),
    Cancel(String),
    Capabilities(Answer<Capabilities>),
}

/// What waits for its turn, and who hears what became of it.
type Next = (Notification, Vec<Answer<()>>);

struct Notice {
    id: String,
    /// The number that the server gave it, or zero while it does not show.
    number: u32,
    /// The call that shows it, and who waits for the answer.
    asked: Option<(u32, Vec<Answer<()>>)>,
    /// What takes its place after that call. Only the last one counts.
    next: Option<Next>,
    /// Whether it goes away after that call.
    closes: bool,
    token: Option<String>,
    clicks: Arc<Clicks>,
}

#[derive(Default)]
struct Notices {
    follows: bool,
    /// What the server can do, and whether it reads markup in a body.
    can: Option<(Capabilities, bool)>,
    asked: Option<u32>,
    curious: Vec<Answer<Capabilities>>,
    all: Vec<Notice>,
}

impl Notices {
    /// Asks what the server can do, or sends what waited for that.
    fn go_on(&mut self, bus: &mut Connection) {
        let Some((can, markup)) = self.can else {
            if self.asked.is_none() {
                self.asked = Some(call(bus, "GetCapabilities", "", &Out::default()));
            }
            return;
        };
        for answer in self.curious.drain(..) {
            answer(Ok(can));
        }
        for notice in &mut self.all {
            if notice.asked.is_none()
                && let Some((notification, answers)) = notice.next.take()
            {
                let body = describe(&notification, notice.number, can.actions, markup);
                notice.asked = Some((call(bus, "Notify", "susssasa{sv}i", &body), answers));
            }
        }
    }

    /// Goes on with the notice at `at` once no call for it is on its way.
    fn settle(&mut self, bus: &mut Connection, at: usize) {
        let notice = &self.all[at];
        if notice.asked.is_some() {
            return;
        }
        if notice.closes && notice.number != 0 {
            let mut body = Out::default();
            body.u32(notice.number);
            call(bus, "CloseNotification", "u", &body);
        }
        if notice.closes || notice.number == 0 && notice.next.is_none() {
            self.all.swap_remove(at);
        } else {
            self.go_on(bus);
        }
    }

    /// Reads what the server tells of one that shows.
    fn learn(&mut self, bus: &mut Connection, message: &Message<'_>) {
        let mut body = message.body();
        let Some(number) = body.u32().filter(|number| *number != 0) else {
            return;
        };
        let Some(at) = self.all.iter().position(|own| own.number == number) else {
            return;
        };
        let notice = &mut self.all[at];
        match (message.member, message.signature) {
            ("NotificationClosed", "uu") => {
                notice.number = 0;
                self.settle(bus, at);
            }
            ("ActivationToken", "us") => notice.token = body.str().map(String::from),
            ("ActionInvoked", "us") => {
                let Some(action) = body.str() else {
                    return;
                };
                notice.clicks.come(Click {
                    notification: notice.id.clone(),
                    action: (action != DEFAULT).then(|| action.into()),
                    token: notice.token.take(),
                });
            }
            _ => {}
        }
    }

    /// Forgets the numbers of a server that went. The next one gives them to others.
    fn forget(&mut self) {
        self.can = None;
        for notice in &mut self.all {
            notice.number = 0;
        }
        self.all
            .retain(|notice| notice.asked.is_some() || notice.next.is_some());
    }

    /// Refuses all that the server was not asked for yet.
    fn refuse_waiting(&mut self) {
        refuse(self.curious.drain(..));
        for notice in &mut self.all {
            if let Some((_, answers)) = notice.next.take() {
                refuse(answers);
            }
        }
        self.all
            .retain(|notice| notice.asked.is_some() || notice.number != 0);
    }
}

impl Notify for Notices {
    fn is_idle(&self) -> bool {
        self.all.is_empty() && self.curious.is_empty()
    }

    fn grant(&mut self, bus: Option<&mut Connection>, wish: Wish) {
        let Some(bus) = bus else {
            return wish.refuse();
        };
        if !std::mem::replace(&mut self.follows, true) {
            bus.follow(&format!(
                "type='signal',sender='{SERVER}',path='{PATH}',interface='{SERVER}'"
            ));
            bus.follow(&format!(
                "type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',\
                 arg0='{SERVER}'"
            ));
        }
        match wish {
            Wish::Send(notification, clicks, answer) => {
                let known = self.all.iter().position(|own| own.id == notification.id);
                let at = known.unwrap_or_else(|| {
                    self.all.push(Notice {
                        id: notification.id.clone(),
                        number: 0,
                        asked: None,
                        next: None,
                        closes: false,
                        token: None,
                        clicks: Arc::clone(&clicks),
                    });
                    self.all.len() - 1
                });
                let notice = &mut self.all[at];
                notice.closes = false;
                notice.clicks = clicks;
                let mut answers = notice.next.take().map_or_else(Vec::new, |next| next.1);
                answers.push(answer);
                notice.next = Some((notification, answers));
                self.go_on(bus);
            }
            Wish::Cancel(id) => {
                let Some(at) = self.all.iter().position(|own| own.id == id) else {
                    return;
                };
                let notice = &mut self.all[at];
                if let Some((_, answers)) = notice.next.take() {
                    refuse(answers);
                }
                notice.closes = true;
                self.settle(bus, at);
            }
            Wish::Capabilities(answer) => {
                self.curious.push(answer);
                self.go_on(bus);
            }
        }
    }

    fn hear(&mut self, bus: &mut Connection, message: &Message<'_>) {
        match message.kind {
            RETURN | ERROR if self.asked == Some(message.answers) => {
                self.asked = None;
                self.can = (message.kind == RETURN)
                    .then(|| capabilities(message))
                    .flatten();
                if self.can.is_some() {
                    self.go_on(bus);
                } else {
                    self.refuse_waiting();
                }
            }
            RETURN | ERROR => {
                let at = self.all.iter().position(|notice| {
                    let asked = notice.asked.as_ref();
                    asked.is_some_and(|(serial, _)| *serial == message.answers)
                });
                let Some(at) = at else {
                    return;
                };
                let number = (message.kind == RETURN && message.signature == "u")
                    .then(|| message.body().u32())
                    .flatten()
                    .filter(|number| *number != 0);
                let answers = self.all[at].asked.take().map_or_else(Vec::new, |own| own.1);
                if let Some(number) = number {
                    self.all[at].number = number;
                    for answer in answers {
                        answer(Ok(()));
                    }
                } else {
                    refuse(answers);
                }
                self.settle(bus, at);
            }
            SIGNAL if message.interface == SERVER && message.path == PATH => {
                self.learn(bus, message);
            }
            SIGNAL if message.interface == BUS && message.member == "NameOwnerChanged" => {
                let mut body = message.body();
                let (name, before) = (body.str(), body.str());
                if name == Some(SERVER) && before.is_some_and(|before| !before.is_empty()) {
                    self.forget();
                }
            }
            _ => {}
        }
    }

    fn lose(&mut self) {
        let lost = std::mem::take(self);
        refuse(lost.curious);
        for notice in lost.all {
            refuse(notice.asked.into_iter().flat_map(|own| own.1));
            refuse(notice.next.into_iter().flat_map(|own| own.1));
        }
    }
}

impl Wish {
    /// Hands this to the thread.
    pub(crate) fn post(self) {
        super::post(self.into_wish());
    }

    /// Adds what the thread serves it with.
    fn into_wish(self) -> super::Wish {
        let new = NewNotices(|| Box::<Notices>::default());
        super::Wish::Notice(Box::new(self), new)
    }

    /// Answers that there is no server.
    fn refuse(self) {
        match self {
            Wish::Send(_, _, answer) => refuse([answer]),
            Wish::Capabilities(answer) => refuse([answer]),
            Wish::Cancel(_) => {}
        }
    }
}

fn refuse<T>(answers: impl IntoIterator<Item = Answer<T>>) {
    for answer in answers {
        answer(Err(NotifyError::Unavailable));
    }
}

fn call(bus: &mut Connection, member: &str, signature: &str, body: &Out) -> u32 {
    let head = Head {
        kind: CALL,
        path: PATH,
        interface: SERVER,
        member,
        to: SERVER,
        signature,
        ..Head::default()
    };
    bus.send(head, body)
}

/// Writes what the server shows in place of the notification `number`.
fn describe(notification: &Notification, number: u32, actions: bool, markup: bool) -> Out {
    let mut out = Out::default();
    let program = std::env::current_exe().ok();
    let name = program.as_ref().and_then(|path| path.file_name());
    out.str(&name.unwrap_or_default().to_string_lossy());
    out.u32(number);
    out.str("");
    out.str(&notification.title);
    if markup {
        out.str(&escape(&notification.body));
    } else {
        out.str(&notification.body);
    }
    out.array(4, |out| {
        if actions {
            out.str(DEFAULT);
            out.str("Open");
            for action in &notification.actions {
                out.str(&action.id);
                out.str(&action.label);
            }
        }
    });
    out.array(8, |_| {});
    // The server decides how long it shows.
    out.u32(u32::MAX);
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn capabilities(message: &Message<'_>) -> Option<(Capabilities, bool)> {
    if message.signature != "as" {
        return None;
    }
    let mut body = message.body();
    let end = body.array(4)?;
    let (mut can, mut markup) = (Capabilities::default(), false);
    while body.is_before(end) {
        match body.str()? {
            "actions" => can.actions = true,
            "body" => can.body = true,
            "persistence" => can.persistence = true,
            "body-markup" => markup = true,
            _ => {}
        }
    }
    Some((can, markup))
}

#[cfg(test)]
#[path = "notices_tests.rs"]
mod tests;
