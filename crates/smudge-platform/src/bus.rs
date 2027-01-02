//! The session bus and the bus of assistive technology, on one thread for the process.
//!
//! The thread sleeps until a bus or the app has news. It starts with the first service
//! that needs a bus. It ends when there is no bus or nothing needs one any more, and the
//! app goes on without it.

use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, PoisonError};

use rustix::event::{PollFd, PollFlags, poll};

use crate::color_scheme::Appearance;

#[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
mod atspi;
mod connection;
#[cfg(feature = "_window")]
pub(crate) mod dialogs;
#[cfg(all(feature = "kms", target_os = "linux"))]
mod files;
#[cfg(all(feature = "kms", target_os = "linux"))]
pub(crate) mod login;
pub(crate) mod notices;
#[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
pub(crate) mod reader;
#[cfg(feature = "_window")]
mod response;
mod settings;
mod wire;

use connection::Connection;
pub(crate) use settings::Setting;
use settings::{ACCENT_COLOR, APPEARANCE, COLOR_SCHEME, CONTRAST, REDUCED_MOTION};
use wire::{CALL, ERROR, Head, Message, Out, RETURN, SIGNAL};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const PALETTE: [&str; 3] = [COLOR_SCHEME, ACCENT_COLOR, CONTRAST];

/// The rule that forwards the portal's settings changes. It names the portal as the
/// sender, and the bus forwards a broadcast under such a rule only from the current owner
/// of that name, so no signal of anybody else gets through, even while a portal replaces
/// another.
const SETTINGS_RULE: &str = "type='signal',interface='org.freedesktop.portal.Settings',\
     member='SettingChanged',sender='org.freedesktop.portal.Desktop'";

/// How often a setting is read again at most because a change raced the read.
const AGAIN: u8 = 2;

type Deliver<T> = Box<dyn FnMut(T) + Send>;

/// What the app asks of the thread.
pub(crate) enum Wish {
    /// Reports the palette, now and whenever it changes.
    Palette(u64, Deliver<Appearance>),
    /// Reports whether the desktop asks for reduced motion, once it says so.
    Motion(u64, Deliver<bool>),
    /// Ends the reports of that number.
    #[cfg(target_os = "linux")]
    End(u64),
    /// Posts a notification, or takes one away.
    Notice(Box<notices::Wish>, NewNotices),
    /// Opens a file dialog, or closes one.
    #[cfg(feature = "_window")]
    Dialog(Box<dialogs::Wish>, NewDialogs),
    /// Tells of the windows that assistive technology reads.
    #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
    Reader(reader::Wish),
}

impl Wish {
    /// Whether it only takes back an earlier one, which went with the thread that had it.
    fn ends(&self) -> bool {
        match self {
            #[cfg(target_os = "linux")]
            Wish::End(_) => true,
            Wish::Notice(wish, _) => matches!(**wish, notices::Wish::Cancel(_)),
            #[cfg(feature = "_window")]
            Wish::Dialog(wish, _) => matches!(**wish, dialogs::Wish::Close(_)),
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            Wish::Reader(reader::Wish::Remove(_) | reader::Wish::Leave) => true,
            _ => false,
        }
    }
}

/// The part of the thread that serves the notifications.
///
/// The thread knows it only through this trait, and a wish brings the way to make it, so
/// a program that sends no notification does not contain the code.
trait Notify {
    /// Whether nothing shows and nobody waits.
    fn is_idle(&self) -> bool;

    /// Does what the app wants, or refuses it without a session bus.
    fn grant(&mut self, bus: Option<&mut Connection>, wish: notices::Wish);

    fn hear(&mut self, bus: &mut Connection, message: &Message<'_>);

    /// Goes on without a session bus.
    fn lose(&mut self);
}

/// Makes what serves the notifications.
pub(crate) struct NewNotices(fn() -> Box<dyn Notify>);

/// The part of the thread that serves the file dialogs, which is beside it for the reason
/// that [`Notify`] gives.
#[cfg(feature = "_window")]
trait Pick {
    /// Whether no dialog is open.
    fn is_idle(&self) -> bool;

    /// Does what the app wants, or refuses it without a session bus.
    fn grant(&mut self, bus: Option<&mut Connection>, wish: dialogs::Wish);

    fn hear(&mut self, bus: &mut Connection, message: &Message<'_>);

    /// Goes on without a session bus.
    fn lose(&mut self);
}

/// Makes what serves the file dialogs.
#[cfg(feature = "_window")]
pub(crate) struct NewDialogs(fn() -> Box<dyn Pick>);

/// What waits for the thread, and the socket that wakes it.
struct Post {
    wishes: Vec<Wish>,
    wake: UnixStream,
}

/// The way to a thread, with nothing in it once that ended.
#[derive(Clone, Default)]
struct Service(Arc<Mutex<Option<Post>>>);

impl Service {
    /// Starts the thread, which connects with `open` once a wish needs that. It begins
    /// with `wish`.
    fn start(open: fn() -> Option<Connection>, wish: Wish) -> std::io::Result<Service> {
        let (wake, woken) = UnixStream::pair()?;
        for side in [&wake, &woken] {
            side.set_nonblocking(true)?;
        }
        let wishes = vec![wish];
        let service = Service(Arc::new(Mutex::new(Some(Post { wishes, wake }))));
        let own = service.clone();
        std::thread::Builder::new()
            .name("smudge-bus".into())
            .spawn(move || Loop::new(open, woken, own).run())?;
        Ok(service)
    }

    /// Hands `wish` to the thread, or back when that ended.
    fn post(&self, wish: Wish) -> Result<(), Wish> {
        let mut post = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(post) = &mut *post else {
            return Err(wish);
        };
        post.wishes.push(wish);
        // It fails only once so many wait that the thread wakes anyway.
        let _ = post.wake.write(&[1]);
        Ok(())
    }
}

/// Hands `wish` to the thread, which starts when there is none.
pub(crate) fn post(wish: Wish) {
    static SERVICE: Mutex<Option<Service>> = Mutex::new(None);
    let mut service = SERVICE.lock().unwrap_or_else(PoisonError::into_inner);
    let posted = match &*service {
        Some(service) => service.post(wish),
        None => Err(wish),
    };
    let Err(wish) = posted else {
        return;
    };
    *service = None;
    if wish.ends() {
        return;
    }
    match Service::start(Connection::open_session, wish) {
        Ok(started) => *service = Some(started),
        Err(error) => {
            let text = format!("the thread for the message bus could not start: {error}");
            smudge_core::diagnostics::warn(&text);
        }
    }
}

/// A setting that the portal was asked for.
#[derive(Clone, Copy)]
struct Ask {
    key: &'static str,
    /// Whether it was asked in the way of the first portals.
    old: bool,
    /// Whether a change arrived since then.
    raced: bool,
    /// How often it may be read again.
    again: u8,
}

/// What the answer to a call is for.
enum Asked {
    Setting(Ask),
    /// Whether accessibility is on.
    #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
    Enabled,
    /// Where the bus of assistive technology is.
    #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
    Address,
}

impl Asked {
    fn setting(&mut self) -> Option<&mut Ask> {
        match self {
            Asked::Setting(ask) => Some(ask),
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            _ => None,
        }
    }
}

struct Loop {
    open: fn() -> Option<Connection>,
    woken: UnixStream,
    service: Service,
    session: Option<Connection>,
    follows_settings: bool,
    asked: Vec<(u32, Asked)>,
    palettes: Vec<(u64, Deliver<Appearance>)>,
    motions: Vec<(u64, Deliver<bool>)>,
    appearance: Appearance,
    notices: Option<Box<dyn Notify>>,
    #[cfg(feature = "_window")]
    dialogs: Option<Box<dyn Pick>>,
    #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
    readers: reader::Readers,
}

impl Loop {
    fn new(open: fn() -> Option<Connection>, woken: UnixStream, service: Service) -> Loop {
        Loop {
            open,
            woken,
            service,
            session: None,
            follows_settings: false,
            asked: Vec::new(),
            palettes: Vec::new(),
            motions: Vec::new(),
            appearance: Appearance::default(),
            notices: None,
            #[cfg(feature = "_window")]
            dialogs: None,
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            readers: reader::Readers::default(),
        }
    }

    /// Serves until it is done.
    fn run(mut self) {
        loop {
            while let Some(wishes) = self.wishes() {
                for wish in wishes {
                    self.grant(wish);
                }
            }
            let done = self.is_done();
            if self.session.as_mut().is_some_and(|bus| !bus.flush()) {
                self.lose();
            }
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            self.readers.flush();
            if done || !self.sleep() {
                return;
            }
            self.hear();
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            self.readers.hear();
        }
    }

    /// Whether there is no session bus or nobody to report to.
    fn is_done(&self) -> bool {
        let idle = self.palettes.is_empty()
            && self.motions.is_empty()
            && self
                .notices
                .as_ref()
                .is_none_or(|notices| notices.is_idle());
        #[cfg(feature = "_window")]
        let idle = idle
            && self
                .dialogs
                .as_ref()
                .is_none_or(|dialogs| dialogs.is_idle());
        #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
        let idle = idle && self.readers.is_empty();
        idle || self.session.is_none()
    }

    /// Takes the wishes that wait. When there are none and the thread is done, nothing
    /// can wait any more from then on.
    fn wishes(&self) -> Option<Vec<Wish>> {
        let mut post = self
            .service
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let wishes = std::mem::take(&mut post.as_mut()?.wishes);
        if !wishes.is_empty() {
            return Some(wishes);
        }
        if self.is_done() {
            *post = None;
        }
        None
    }

    /// Sleeps until there is news. Returns whether that is possible.
    fn sleep(&mut self) -> bool {
        let own = PollFd::from_borrowed_fd(self.woken.as_fd(), PollFlags::IN);
        let idle = self.woken.as_fd();
        let mut fds = [
            own,
            watch(self.session.as_ref(), idle),
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            watch(self.readers.bus(), idle),
        ];
        let slept = poll(&mut fds, None);
        while self.woken.read(&mut [0; 64]).is_ok_and(|count| count == 64) {}
        matches!(slept, Ok(_) | Err(rustix::io::Errno::INTR))
    }

    /// Connects to the session bus if nobody did, and hands it to `ask`.
    fn with_session(&mut self, ask: impl FnOnce(&mut Loop, &mut Connection)) -> bool {
        let Some(mut bus) = self.session.take().or_else(self.open) else {
            return false;
        };
        ask(self, &mut bus);
        self.session = Some(bus);
        true
    }

    fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::Palette(id, mut deliver) => {
                let asks = self.with_session(|this, bus| this.follow_settings(bus, &PALETTE));
                if !asks {
                    deliver(self.appearance);
                }
                self.palettes.push((id, deliver));
            }
            Wish::Motion(id, deliver) => {
                self.with_session(|this, bus| this.follow_settings(bus, &[REDUCED_MOTION]));
                self.motions.push((id, deliver));
            }
            #[cfg(target_os = "linux")]
            Wish::End(id) => {
                self.palettes.retain(|(own, _)| *own != id);
                self.motions.retain(|(own, _)| *own != id);
            }
            Wish::Notice(wish, new) => {
                let mut bus = self.session.take().or_else(self.open);
                let notices = self.notices.get_or_insert_with(new.0);
                notices.grant(bus.as_mut(), *wish);
                self.session = bus;
            }
            #[cfg(feature = "_window")]
            Wish::Dialog(wish, new) => {
                let mut bus = self.session.take().or_else(self.open);
                let dialogs = self.dialogs.get_or_insert_with(new.0);
                dialogs.grant(bus.as_mut(), *wish);
                self.session = bus;
            }
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            Wish::Reader(wish) => {
                if self.readers.grant(wish)
                    && !self.with_session(|this, bus| {
                        this.asked.push((reader::ask_enabled(bus), Asked::Enabled));
                    })
                {
                    self.readers.lose();
                }
            }
        }
    }

    fn follow_settings(&mut self, bus: &mut Connection, keys: &[&'static str]) {
        if !std::mem::replace(&mut self.follows_settings, true) {
            bus.follow(SETTINGS_RULE);
        }
        for key in keys {
            self.read(
                bus,
                Ask {
                    key,
                    old: false,
                    raced: false,
                    again: AGAIN,
                },
            );
        }
    }

    /// Asks the portal for a setting.
    fn read(&mut self, bus: &mut Connection, ask: Ask) {
        let mut body = Out::default();
        body.str(APPEARANCE);
        body.str(ask.key);
        let head = Head {
            kind: CALL,
            path: PORTAL_PATH,
            interface: SETTINGS,
            member: if ask.old { "Read" } else { "ReadOne" },
            to: PORTAL,
            signature: "ss",
            ..Head::default()
        };
        let serial = bus.send(head, &body);
        self.asked.push((serial, Asked::Setting(ask)));
    }

    fn hear(&mut self) {
        let Some(mut bus) = self.session.take() else {
            return;
        };
        let open = bus.receive();
        if bus.each(|bus, message| self.take(bus, message)) && open {
            self.session = Some(bus);
        } else {
            self.lose();
        }
    }

    /// Goes on without the session bus. What it told stays, which is the honest answer on
    /// a machine with none.
    fn lose(&mut self) {
        self.session = None;
        self.follows_settings = false;
        let waited = !self.is_settled();
        self.asked.clear();
        if let Some(notices) = &mut self.notices {
            notices.lose();
        }
        #[cfg(feature = "_window")]
        if let Some(dialogs) = &mut self.dialogs {
            dialogs.lose();
        }
        #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
        self.readers.lose();
        if waited {
            self.report_palette();
        }
    }

    fn take(&mut self, bus: &mut Connection, message: &Message<'_>) {
        match message.kind {
            RETURN | ERROR => {
                let at = self
                    .asked
                    .iter()
                    .position(|(own, _)| *own == message.answers);
                if let Some(at) = at {
                    let (_, asked) = self.asked.swap_remove(at);
                    self.learn(bus, message, asked);
                } else {
                    self.pass(bus, message);
                }
            }
            // The portal only broadcasts, so a signal that names this side as its
            // destination is of somebody else, whatever the rule says.
            SIGNAL if message.interface == SETTINGS && message.to.is_empty() => {
                if message.member == "SettingChanged"
                    && message.path == PORTAL_PATH
                    && message.signature == "ssv"
                    && let Some(setting) = settings::change(message.body())
                {
                    self.change(setting);
                }
            }
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            SIGNAL if message.member == "PropertiesChanged" => {
                if let Some(on) = reader::enabled(message) {
                    self.turn(bus, on);
                }
            }
            _ => self.pass(bus, message),
        }
    }

    /// Hands `message` to the parts that know by themselves whether it is theirs.
    fn pass(&mut self, bus: &mut Connection, message: &Message<'_>) {
        if let Some(notices) = &mut self.notices {
            notices.hear(bus, message);
        }
        #[cfg(feature = "_window")]
        if let Some(dialogs) = &mut self.dialogs {
            dialogs.hear(bus, message);
        }
    }

    /// Connects to the bus of assistive technology, or leaves it.
    #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
    fn turn(&mut self, bus: &mut Connection, on: bool) {
        self.asked
            .retain(|(_, asked)| !matches!(asked, Asked::Address));
        let named = std::env::var("AT_SPI_BUS_ADDRESS").ok();
        match named.filter(|address| !address.is_empty()) {
            _ if !on => self.readers.turn(None),
            Some(address) => self.readers.turn(Some(&address)),
            None => self.asked.push((reader::ask_address(bus), Asked::Address)),
        }
    }

    fn change(&mut self, setting: Setting) {
        for (_, asked) in &mut self.asked {
            if let Some(ask) = asked.setting() {
                ask.raced |= ask.key == setting.key();
            }
        }
        if !self.appearance.update(setting) {
            self.report_motion(setting);
        } else if self.is_settled() {
            self.report_palette();
        }
    }

    fn learn(&mut self, bus: &mut Connection, message: &Message<'_>, asked: Asked) {
        match asked {
            Asked::Setting(ask) => self.learn_setting(bus, message, ask),
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            Asked::Enabled => {
                let mut body = message.body();
                let on = message.kind == RETURN && body.signature() == Some("b");
                if on && body.u32() == Some(1) {
                    self.turn(bus, true);
                }
            }
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            Asked::Address if message.kind == RETURN => self.readers.turn(message.body().str()),
            #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
            Asked::Address => {}
        }
    }

    /// Settles a setting that was read, or reads it again.
    ///
    /// A change that arrives while a read waits may come from the portal that answers or
    /// from one that replaced it, and the bus orders only what one sender sends. A read
    /// that follows goes to whoever is the portal then, so its answer settles the race.
    /// When a read fails or every one raced a change, the last change is the value to go
    /// by. A portal announces a change before it answers with it, so that change is no
    /// older than what the portal answered.
    fn learn_setting(&mut self, bus: &mut Connection, message: &Message<'_>, ask: Ask) {
        let value = (message.kind == RETURN && message.signature == "v")
            .then(|| settings::reply(message.body(), ask.key, ask.old))
            .flatten();
        match value {
            None if !ask.old => return self.read(bus, Ask { old: true, ..ask }),
            Some(_) if ask.raced && ask.again > 0 => {
                let again = ask.again - 1;
                return self.read(
                    bus,
                    Ask {
                        old: false,
                        raced: false,
                        again,
                        ..ask
                    },
                );
            }
            Some(setting) if !ask.raced && !self.appearance.update(setting) => {
                self.report_motion(setting);
            }
            _ => {}
        }
        if ask.key != REDUCED_MOTION && self.is_settled() {
            self.report_palette();
        }
    }

    /// Returns whether no part of the palette is still asked for.
    fn is_settled(&self) -> bool {
        let waits =
            |asked: &Asked| matches!(asked, Asked::Setting(ask) if ask.key != REDUCED_MOTION);
        !self.asked.iter().any(|(_, asked)| waits(asked))
    }

    fn report_palette(&mut self) {
        for (_, deliver) in &mut self.palettes {
            deliver(self.appearance);
        }
    }

    fn report_motion(&mut self, setting: Setting) {
        if let Setting::Motion(value) = setting {
            for (_, deliver) in &mut self.motions {
                deliver(crate::color_scheme::reduced_of(value));
            }
        }
    }
}

/// Watches `bus` for news and for room for what waits. Without a bus it watches `idle` for
/// nothing.
fn watch<'a>(bus: Option<&'a Connection>, idle: BorrowedFd<'a>) -> PollFd<'a> {
    let Some(bus) = bus else {
        return PollFd::from_borrowed_fd(idle, PollFlags::empty());
    };
    let writes = if bus.is_waiting() {
        PollFlags::OUT
    } else {
        PollFlags::empty()
    };
    PollFd::from_borrowed_fd(bus.as_fd(), PollFlags::IN | writes)
}

#[cfg(test)]
#[path = "bus_tests.rs"]
mod tests;
