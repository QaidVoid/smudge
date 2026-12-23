//! Notifications that an app posts by itself, at once or every day at a time.
//!
//! No network and no server takes part. Only Android does this here. Elsewhere
//! [`supported`] is false and each request fails with
//! [`NotifyError::Unsupported`], so shared code needs no `cfg`.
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
        }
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

/// Whether this system posts notifications through this module, which only
/// Android does.
#[cfg(not(target_os = "android"))]
pub fn supported() -> bool {
    false
}

/// Declares the kinds of notifications that the app has. It does nothing here,
/// because only Android has them.
#[cfg(not(target_os = "android"))]
pub fn channels(channels: &[Channel]) {
    let _ = channels;
}

/// Posts a notification now, and calls `on_result` once.
///
/// It always gets [`NotifyError::Unsupported`] here, because only Android posts
/// one this way. `on_result` runs later in the scope that asked, and goes away
/// with it. While no app runs, it is called at once.
#[cfg(not(target_os = "android"))]
pub fn send(notification: Notification, on_result: impl FnOnce(Result<(), NotifyError>) + 'static) {
    drop(notification);
    unsupported(on_result);
}

/// Has a notification posted at the times of `when`, also while the app does not
/// run, and calls `on_result` once.
///
/// It always gets [`NotifyError::Unsupported`] here, because only Android posts
/// one this way. `on_result` runs later in the scope that asked, and goes away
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

/// Ends the schedule of the notification with this id, and takes it away where
/// it shows. It does nothing here, because only Android has any.
#[cfg(not(target_os = "android"))]
pub fn cancel(id: &str) {
    let _ = id;
}

/// Calls `on_tap` with the id of each notification that the person taps. It does
/// nothing here, because only Android has any.
#[cfg(not(target_os = "android"))]
pub fn on_tap(on_tap: impl Fn(&str) + 'static) {
    drop(on_tap);
}

#[cfg(not(target_os = "android"))]
fn unsupported(on_result: impl FnOnce(Result<(), NotifyError>) + 'static) {
    let answer = Err(NotifyError::Unsupported);
    if Owner::app_scope().is_none() {
        return on_result(answer);
    }
    let mut on_result = Some(on_result);
    timer::after(Duration::ZERO, move || {
        if let Some(on_result) = on_result.take() {
            on_result(answer);
        }
    });
}

#[cfg(all(test, not(target_os = "android")))]
#[path = "notify_tests.rs"]
mod tests;
