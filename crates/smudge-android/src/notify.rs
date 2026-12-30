//! Notifications that the app posts by itself, at once or every day at a time.
//!
//! `smudge::notify` holds the same functions for every system.
//!
//! Java keeps the schedules, sets the alarm for the next one and posts it, all
//! without the native library, because Android starts the process of the app only
//! for that moment.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::reactive::{Owner, WeakOwner, provide_context};
use smudge_core::timer;
use smudge_platform::notify::{
    Capabilities, Channel, Click, Importance, Notification, NotifyError, Schedule,
};

use crate::bridge::{Bridge, Reply, bridge};

/// What Java answers, in one byte.
const POSTED: u8 = 0;
const NOT_ALLOWED: u8 = 1;
const CHANNEL_OFF: u8 = 2;
const UNKNOWN_CHANNEL: u8 = 3;
const UNDECLARED: u8 = 4;

/// Whether this system posts notifications through this module, which is true
/// here.
pub fn supported() -> bool {
    true
}

/// Declares the kinds of notifications that the app has.
///
/// Call it when the app starts, before the first [`send`] or [`schedule`] that
/// names one of them. Android keeps a channel. Declaring it again changes its
/// name, and leaves its importance to the person. One without an id or a name is
/// left out, and Android's log says so.
///
/// While no app runs, this does nothing.
pub fn channels(channels: &[Channel]) {
    let Some((notify, _)) = Notify::here() else {
        return;
    };
    let mut message = Vec::new();
    for channel in channels {
        message.push(match channel.importance {
            Importance::Quiet => 0,
            Importance::Urgent => 2,
            _ => 1,
        });
        write_text(&mut message, &channel.id);
        write_text(&mut message, &channel.name);
    }
    notify.call("channels", &message, |_| {});
}

/// Tells what Android does with a notification, and calls `on_result` once, at once.
///
/// It shows the text and keeps the notification until the person has seen it. It shows
/// none of the [`actions`](Notification::actions).
pub fn capabilities(on_result: impl FnOnce(Result<Capabilities, NotifyError>) + 'static) {
    let mut can = Capabilities::default();
    (can.body, can.persistence) = (true, true);
    on_result(Ok(can));
}

/// Posts a notification now, and calls `on_result` once.
///
/// `on_result` runs later in the scope that asked, and goes away with it. It
/// gets an error when the person cannot see the notification, such as
/// [`NotifyError::NotAllowed`]. Since Android 13 an app has to ask for
/// [`Permission::Notifications`](smudge_platform::permissions::Permission::Notifications)
/// first.
///
/// One with an id that shows already takes its place. While no app runs,
/// `on_result` gets [`NotifyError::Unavailable`] at once.
pub fn send(notification: Notification, on_result: impl FnOnce(Result<(), NotifyError>) + 'static) {
    ask("send", Vec::new(), &notification, on_result);
}

/// Has a notification posted at the times of `when`, also while the app does not
/// run, and calls `on_result` once.
///
/// The app's `Cargo.toml` has to say `notifications = { scheduled = true }` in
/// `[package.metadata.smudge.android]`. `on_result` runs later in the scope that
/// asked, and goes away with it.
///
/// - The first one comes at the next such time.
/// - A schedule with the same id takes the place of the one before it, so an app
///   can call this at every start. With the same time it changes only the text,
///   and it is how the app learns that the person has turned notifications off.
/// - With [`NotifyError::NotAllowed`] and [`NotifyError::ChannelOff`] the schedule
///   is kept, and nothing appears until the person changes that. The other errors
///   keep nothing and leave a schedule from before as it is.
/// - Android 10 and 11 post it at the chosen time. Later versions do so within an
///   hour, and later while the phone saves its battery. When more than three hours
///   have passed, whatever the reason, that day is left out.
/// - A day has one, also when the clock or the time zone changes. A new time that
///   is still to come on that day brings one more. A time that the change to
///   summer time leaves out comes when the clock goes on, and one that comes twice
///   in autumn counts the first time.
/// - A forced stop in the system's settings ends everything until the app starts
///   again.
/// - A phone without room to store the schedule answers with
///   [`NotifyError::Unavailable`]. While there is none, no schedule posts anything,
///   because the day could not be noted as done.
///
/// While no app runs, `on_result` gets [`NotifyError::Unavailable`] at once.
pub fn schedule(
    notification: Notification,
    when: Schedule,
    on_result: impl FnOnce(Result<(), NotifyError>) + 'static,
) {
    let time = match when {
        Schedule::Daily { hour, minute } => vec![hour, minute],
        _ => vec![u8::MAX; 2],
    };
    ask("schedule", time, &notification, on_result);
}

/// Ends the schedule of the notification with this id, and takes it away where
/// it shows.
///
/// When the phone has no room to store that, the schedule ends only until the
/// app's process does, and can be back at the next start. An app that calls this
/// at every start while the reminder is off ends it then.
///
/// While no app runs, this does nothing.
pub fn cancel(id: &str) {
    if let Some((notify, _)) = Notify::here() {
        notify.call("cancel", id.as_bytes(), |_| {});
    }
}

/// Calls `on_click` with each tap on a notification, as [`on_tap`] does, whose place it
/// takes. No click has an action or a token here.
pub fn on_click(on_click: impl Fn(Click) + 'static) {
    on_tap(move |id| on_click(Click::new(id)));
}

/// Calls `on_tap` with the id of each notification that the person taps, in the
/// scope that called this.
///
/// A tap also opens the app. One that starts it, or that comes while nothing
/// listens, waits for this function, and each arrives once. A new `on_tap` takes
/// the place of the one before it.
///
/// Another app can open this one with an id that it made up, so take an unknown
/// one as no id at all, and do nothing that only the person may decide.
///
/// While no app runs, this drops `on_tap`.
pub fn on_tap(on_tap: impl Fn(&str) + 'static) {
    let Some((notify, owner)) = Notify::here() else {
        return;
    };
    notify
        .tapped
        .replace(Some((owner.downgrade(), Rc::new(on_tap))));
    let waiting = Rc::downgrade(&notify);
    timer::after(Duration::ZERO, move || {
        if let Some(notify) = waiting.upgrade() {
            notify.deliver();
        }
    });
}

/// Sends a notification to Java for `method`, after what the method needs
/// besides.
fn ask(
    method: &str,
    mut message: Vec<u8>,
    notification: &Notification,
    on_result: impl FnOnce(Result<(), NotifyError>) + 'static,
) {
    let Some((notify, owner)) = Notify::here() else {
        return on_result(Err(NotifyError::Unavailable));
    };
    let is_time = message.is_empty() || message[0] < 24 && message[1] < 60;
    let owner = owner.downgrade();
    let answer = move |result| {
        owner.with(|| on_result(result));
    };
    if !is_time {
        return notify.call("wait", &[], move |_| answer(Err(NotifyError::NoSuchTime)));
    }
    let channel = notification.channel.as_deref();
    message.push(u8::from(channel.is_some()));
    for text in [
        &notification.id,
        channel.unwrap_or_default(),
        &notification.title,
        &notification.body,
    ] {
        write_text(&mut message, text);
    }
    notify.call(method, &message, move |reply| {
        answer(match reply {
            Reply::Ok(code) => match code.first() {
                Some(&POSTED) => Ok(()),
                Some(&NOT_ALLOWED) => Err(NotifyError::NotAllowed),
                Some(&CHANNEL_OFF) => Err(NotifyError::ChannelOff),
                Some(&UNKNOWN_CHANNEL) => Err(NotifyError::UnknownChannel),
                Some(&UNDECLARED) => Err(NotifyError::Undeclared),
                _ => Err(NotifyError::Unavailable),
            },
            _ => Err(NotifyError::Unavailable),
        });
    });
}

/// Appends a text after its length in bytes.
fn write_text(message: &mut Vec<u8>, text: &str) {
    let length = u32::try_from(text.len()).unwrap_or(u32::MAX);
    message.extend(length.to_be_bytes());
    message.extend(text.as_bytes());
}

type OnTap = (WeakOwner, Rc<dyn Fn(&str)>);

/// The notifications of the app that runs, which its root scope owns.
struct Notify {
    bridge: Bridge,
    root: WeakOwner,
    tapped: RefCell<Option<OnTap>>,
    /// The ids of taps that nobody has heard.
    taps: RefCell<VecDeque<String>>,
}

impl Notify {
    /// Returns those of the current app and the scope that asks.
    fn here() -> Option<(Rc<Notify>, Owner)> {
        let (owner, root) = Owner::app_scope()?;
        if let Some(notify) = root.local_context::<Rc<Notify>>() {
            return Some((notify, owner));
        }
        let notify = root.with(|| {
            let notify = Rc::new(Notify {
                bridge: bridge("dev.smudge.Notifications"),
                root: root.downgrade(),
                tapped: RefCell::default(),
                taps: RefCell::default(),
            });
            provide_context(Rc::clone(&notify));
            let heard = Rc::downgrade(&notify);
            notify.bridge.on_event(move |id| {
                if let Some(notify) = heard.upgrade() {
                    let id = String::from_utf8_lossy(id).into_owned();
                    notify.taps.borrow_mut().push_back(id);
                    notify.deliver();
                }
            });
            notify
        });
        Some((notify, owner))
    }

    /// Calls Java from the root scope, because a request goes on when the scope
    /// that made it is gone.
    fn call(&self, method: &str, message: &[u8], on_reply: impl FnOnce(Reply) + 'static) {
        self.root
            .with(|| self.bridge.call(method, message, on_reply));
    }

    /// Hands over the taps that wait, while someone listens.
    fn deliver(&self) {
        loop {
            let Some((owner, on_tap)) = self.tapped.borrow().clone() else {
                return;
            };
            let Some(id) = self.taps.borrow_mut().pop_front() else {
                return;
            };
            if owner.with(|| on_tap(&id)).is_none() {
                self.taps.borrow_mut().push_front(id);
                self.tapped.replace(None);
                return;
            }
        }
    }
}

#[cfg(test)]
#[path = "notify_tests.rs"]
mod tests;
