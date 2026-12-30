//! Notifications that an app posts by itself, at once or every day at a time.
//!
//! No network takes part. Android does all of it. A desktop on Linux or a BSD posts
//! at once through its notification server, and has no schedule. Elsewhere
//! [`supported`] is false and each request fails with [`NotifyError::Unsupported`],
//! so shared code needs no `cfg`.
//!
//! # Examples
//!
//! ```
//! use smudge_core::reactive::{WriteSignal, prelude::*};
//! use smudge_platform::notify::{self, Notification, Schedule};
//!
//! fn remind(hour: u8, minute: u8, problem: WriteSignal<String>) {
//!     let reminder = Notification::new("daily", "Time to measure", "It takes two minutes.");
//!     let when = Schedule::Daily { hour, minute };
//!     notify::schedule(reminder, when, move |answer| {
//!         problem.set(answer.err().map(|error| error.to_string()).unwrap_or_default());
//!     });
//! }
//! ```

use std::error::Error;
use std::fmt;
#[cfg(not(target_os = "android"))]
use std::time::Duration;

#[cfg(not(target_os = "android"))]
use smudge_core::reactive::Owner;
#[cfg(not(target_os = "android"))]
use smudge_core::timer;

#[cfg(any(
    all(
        feature = "_window",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ),
    all(feature = "kms", target_os = "linux")
))]
#[path = "notify/desktop.rs"]
pub(crate) mod system;
#[cfg(not(any(
    target_os = "android",
    all(
        feature = "_window",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "ios",
            target_os = "macos"
        ))
    ),
    all(feature = "kms", target_os = "linux")
)))]
#[path = "notify/none.rs"]
mod system;

/// A notification of the app.
///
/// Its text can be read by whoever sees the lock screen, and a scheduled one
/// also stays in the app's storage. Leave out what is private, such as anything
/// about a person's health.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Notification {
    /// What tells it apart. Another one with the same id takes its place, and
    /// a tap on it gives this to the app.
    pub id: String,
    /// The id of the [`Channel`] that it belongs to. Without one it belongs to a
    /// channel that has the name of the app.
    pub channel: Option<String>,
    /// The first line.
    pub title: String,
    /// The text below, which can be empty.
    pub body: String,
    /// The buttons below the text. Android shows none of them, and neither does a
    /// desktop whose [`Capabilities`] have no actions.
    pub actions: Vec<Action>,
}

impl Notification {
    /// Describes a notification without a channel of its own.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Notification {
        Notification {
            id: id.into(),
            channel: None,
            title: title.into(),
            body: body.into(),
            actions: Vec::new(),
        }
    }

    /// Adds a button that says `label`. A press on it gives `id` to [`on_click`].
    ///
    /// The id `default` stands for a click on the notification itself, so a button
    /// takes another one.
    ///
    /// ```
    /// use smudge_platform::notify::Notification;
    ///
    /// let note = Notification::new("mail", "New message", "From Ada")
    ///     .action("read", "Mark as read")
    ///     .action("answer", "Answer");
    /// ```
    pub fn action(mut self, id: impl Into<String>, label: impl Into<String>) -> Notification {
        self.actions.push(Action {
            id: id.into(),
            label: label.into(),
        });
        self
    }

    /// Puts it into the [`Channel`] with this id.
    pub fn channel(mut self, id: impl Into<String>) -> Notification {
        self.channel = Some(id.into());
        self
    }
}

/// Shows no text, which can belong to the person.
impl fmt::Debug for Notification {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Notification")
    }
}

/// A button of a notification.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Action {
    /// What tells it apart, which nobody sees.
    pub id: String,
    /// What it says.
    pub label: String,
}

/// Shows no text, which can belong to the person.
impl fmt::Debug for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Action")
    }
}

/// A click on a notification of the app, which [`on_click`] receives.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Click {
    /// The id of the [`Notification`].
    pub notification: String,
    /// The id of the [`Action`] whose button was pressed, or none for a click on the
    /// notification itself.
    pub action: Option<String>,
    /// What lets a window of the app come to the front on Wayland, if the server gave
    /// it. `wayland::focus_with` takes it.
    pub token: Option<String>,
}

impl Click {
    /// Describes a click on the notification itself.
    pub fn new(notification: impl Into<String>) -> Click {
        Click {
            notification: notification.into(),
            action: None,
            token: None,
        }
    }
}

/// Shows no id and no token, which can belong to the person.
impl fmt::Debug for Click {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Click")
    }
}

/// What the system does with a notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Capabilities {
    /// It shows the buttons. A desktop without this tells of no clicks either.
    pub actions: bool,
    /// It shows the text below the first line.
    pub body: bool,
    /// It keeps the notification until the person has seen it.
    pub persistence: bool,
}

/// When a scheduled notification appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Schedule {
    /// Every day at a time of the clock on the wall, wherever the person is.
    Daily {
        /// The hour, from 0 to 23.
        hour: u8,
        /// The minute, from 0 to 59.
        minute: u8,
    },
}

/// A kind of notifications, which the person can turn off or make silent in the
/// system's settings without the others.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Channel {
    /// What tells it apart, which nobody sees.
    pub id: String,
    /// The name that the settings show, which cannot be empty.
    pub name: String,
    /// How much it interrupts, until the person changes it.
    pub importance: Importance,
}

impl Channel {
    /// Describes a channel of [`Importance::Normal`].
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Channel {
        Channel {
            id: id.into(),
            name: name.into(),
            importance: Importance::Normal,
        }
    }

    /// Changes how much it interrupts.
    pub fn importance(mut self, importance: Importance) -> Channel {
        self.importance = importance;
        self
    }
}

/// How much the notifications of a [`Channel`] interrupt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Importance {
    /// They make no sound.
    Quiet,
    /// They make a sound.
    #[default]
    Normal,
    /// They make a sound and show over what the person does.
    Urgent,
}

/// Why a notification does not appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotifyError {
    /// This system posts no notifications for an app.
    Unsupported,
    /// The person has not allowed notifications, or has turned them off. A
    /// schedule is kept all the same, and posts again once they are allowed.
    /// [`permissions`](crate::permissions) asks for that.
    NotAllowed,
    /// The person has turned this channel off, which only the system's settings
    /// change. A schedule is kept all the same.
    ChannelOff,
    /// No [`Channel`] with this id was declared. Nothing is scheduled.
    UnknownChannel,
    /// The app's `Cargo.toml` does not say that it posts or schedules
    /// notifications. Nothing is scheduled.
    Undeclared,
    /// The day has no such time. Nothing is scheduled.
    NoSuchTime,
    /// No app runs that could ask, the system refused, or there was no room to
    /// store the schedule. The one before it goes on then.
    Unavailable,
}

impl fmt::Display for NotifyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            NotifyError::Unsupported => "this system posts no notifications for an app",
            NotifyError::NotAllowed => "notifications of this app are not allowed",
            NotifyError::ChannelOff => "this kind of notifications is turned off",
            NotifyError::UnknownChannel => "no channel with this id was declared",
            NotifyError::Undeclared => {
                "Cargo.toml does not say that the app posts or schedules notifications"
            }
            NotifyError::NoSuchTime => "the day has no such time",
            NotifyError::Unavailable => "the system took no notification",
        })
    }
}

impl Error for NotifyError {}

/// Whether this system posts notifications through this module.
///
/// It is true on a desktop of Linux and the BSDs, also for one without a notification
/// server, which [`capabilities`] tells apart.
#[cfg(not(target_os = "android"))]
pub fn supported() -> bool {
    system::SUPPORTED
}

/// Declares the kinds of notifications that the app has. It does nothing here,
/// because only Android has them.
#[cfg(not(target_os = "android"))]
pub fn channels(channels: &[Channel]) {
    let _ = channels;
}

/// Asks what the system does with a notification, and calls `on_result` once.
///
/// `on_result` runs later in the scope that asked, and goes away with it. It gets
/// [`NotifyError::Unavailable`] on a desktop without a notification server, and after
/// 25 seconds without an answer. While no app runs, it is called at once.
#[cfg(not(target_os = "android"))]
pub fn capabilities(on_result: impl FnOnce(Result<Capabilities, NotifyError>) + 'static) {
    system::capabilities(on_result);
}

/// Posts a notification now, and calls `on_result` once.
///
/// One with an id that shows already takes its place. `on_result` runs later in the
/// scope that asked, and goes away with it. It gets [`NotifyError::Unavailable`] on a
/// desktop without a notification server, and after 25 seconds without an answer.
/// While no app runs, it is called at once.
///
/// The server decides how long the notification shows, and the channel does not
/// matter there. The notification stays when the app ends, but its clicks go nowhere
/// then.
#[cfg(not(target_os = "android"))]
pub fn send(notification: Notification, on_result: impl FnOnce(Result<(), NotifyError>) + 'static) {
    system::send(notification, on_result);
}

/// Has a notification posted at the times of `when`, also while the app does not
/// run, and calls `on_result` once.
///
/// It always gets [`NotifyError::Unsupported`] here, because only Android has
/// schedules. `on_result` runs later in the scope that asked, and goes away
/// with it. While no app runs, it is called at once.
#[cfg(not(target_os = "android"))]
pub fn schedule(
    notification: Notification,
    when: Schedule,
    on_result: impl FnOnce(Result<(), NotifyError>) + 'static,
) {
    let _ = (notification, when);
    unsupported(on_result);
}

/// Takes the notification with this id away where it shows. One that waits for its
/// turn does not show any more, and its `on_result` gets [`NotifyError::Unavailable`].
#[cfg(not(target_os = "android"))]
pub fn cancel(id: &str) {
    system::cancel(id);
}

/// Calls `on_click` with each click on a notification or one of its buttons, in the
/// scope that called this.
///
/// Clicks wait while nothing listens, up to 64, and each arrives once. A new
/// `on_click` takes the place of the one before it, and of the one that [`on_tap`]
/// set. While no app runs, this drops `on_click`.
#[cfg(not(target_os = "android"))]
pub fn on_click(on_click: impl Fn(Click) + 'static) {
    system::on_click(on_click);
}

/// Calls `on_tap` with the id of each notification that the person clicks, and leaves
/// out the clicks on buttons. [`on_click`] hears those as well.
#[cfg(not(target_os = "android"))]
pub fn on_tap(on_tap: impl Fn(&str) + 'static) {
    on_click(move |click| {
        if click.action.is_none() {
            on_tap(&click.notification);
        }
    });
}

#[cfg(not(target_os = "android"))]
fn unsupported<T: 'static>(on_result: impl FnOnce(Result<T, NotifyError>) + 'static) {
    if Owner::app_scope().is_none() {
        return on_result(Err(NotifyError::Unsupported));
    }
    let mut on_result = Some(on_result);
    timer::after(Duration::ZERO, move || {
        if let Some(on_result) = on_result.take() {
            on_result(Err(NotifyError::Unsupported));
        }
    });
}

#[cfg(all(test, not(target_os = "android")))]
#[path = "notify_tests.rs"]
mod tests;
