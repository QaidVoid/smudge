//! Desktop appearance and reduced motion, watched over the settings portal.
//!
//! One watcher settles the scheme, accent and contrast before the window's
//! first frame. A separate watcher follows reduced motion only on request.

use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use smudge_core::geometry::Color;
use smudge_core::theme::ColorScheme;

mod dbus;

use dbus::{ACCENT_COLOR, COLOR_SCHEME, CONTRAST, REDUCED_MOTION, Setting};

/// The desktop preferences that determine the window's palette together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Appearance {
    /// The preferred scheme, if the portal has one.
    pub(crate) scheme: Option<ColorScheme>,
    /// The desktop's opaque accent, or none for the built-in palette.
    pub(crate) accent: Option<Color>,
    /// Whether the desktop requests more contrast.
    pub(crate) contrast: bool,
}

impl Appearance {
    /// Applies a palette change without resetting the other settings.
    fn update(&mut self, setting: Setting) -> bool {
        match setting {
            Setting::Scheme(value) => self.scheme = Some(scheme_of(value)),
            Setting::Accent(accent) => self.accent = accent,
            Setting::Contrast(contrast) => self.contrast = contrast,
            Setting::Motion(_) => return false,
        }
        true
    }
}

/// A watcher's connection to the bus.
#[derive(Default)]
enum Link {
    /// The watcher has yet to connect.
    #[default]
    Opening,
    Open(UnixStream),
    /// The watcher has to end.
    Ended,
}

/// A watcher that runs until it is told to end.
#[derive(Clone, Default)]
pub(crate) struct Watch(Arc<Mutex<Link>>);

impl Watch {
    /// Ends the watcher, which drops what it delivers to. One that waits for
    /// the bus to accept it ends after that.
    pub(crate) fn end(&self) {
        if let Link::Open(stream) = self.replace(Link::Ended) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Lets [`Watch::end`] reach `connection`, and returns whether the watcher
    /// goes on.
    fn follow(&self, connection: &dbus::Connection) -> bool {
        let Some(stream) = connection.stream() else {
            return false;
        };
        let ended = matches!(self.replace(Link::Open(stream)), Link::Ended);
        if ended {
            self.end();
        }
        !ended
    }

    fn replace(&self, link: Link) -> Link {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *held, link)
    }
}

/// The match rule that forwards the portal's settings changes. It names the
/// portal as sender, and the bus forwards a broadcast that names a
/// well-known sender only from that name's current owner, so no other
/// connection's signals get through, even across a portal restart.
const MATCH_RULE: &str = "type='signal',interface='org.freedesktop.portal.Settings',\
     member='SettingChanged',sender='org.freedesktop.portal.Desktop'";

/// Reports the initial palette together, then each change on the same
/// thread. A desktop with no bus reports the defaults to release the
/// window's first frame.
pub(crate) fn start(deliver: impl Fn(Appearance) + Send + 'static) -> Watch {
    spawn("smudge-color-scheme", move |connection| {
        run(connection, deliver)
    })
}

/// Starts the watcher that reports whether the desktop asks for reduced
/// motion. A desktop with no answer reports nothing here.
pub(crate) fn start_reduced_motion(deliver: impl Fn(bool) + Send + 'static) -> Watch {
    spawn("smudge-reduced-motion", move |connection| {
        run_motion(connection, deliver)
    })
}

fn spawn(name: &str, watch: impl FnOnce(Option<dbus::Connection>) + Send + 'static) -> Watch {
    let running = Watch::default();
    let link = running.clone();
    let spawned = thread::Builder::new()
        .name(String::from(name))
        // The bus went away, or the desktop serves no portal. The app keeps
        // what it holds, which is the honest answer on a machine with none.
        .spawn(move || {
            let connection = dbus::Connection::connect();
            if connection.as_ref().is_none_or(|open| link.follow(open)) {
                watch(connection);
            }
        });
    if let Err(error) = spawned {
        smudge_core::diagnostics::warn(&format!("the {name} watcher could not start: {error}"));
    }
    running
}

fn subscribe(connection: Option<dbus::Connection>) -> Option<dbus::Connection> {
    let mut connection = connection?;
    connection.hello()?;
    connection.add_match(MATCH_RULE)?;
    Some(connection)
}

/// Settles each read, including signals for a key already read while
/// another was in flight. Even a portal with missing keys can announce
/// a value later.
fn run(connection: Option<dbus::Connection>, mut deliver: impl FnMut(Appearance)) {
    let mut appearance = Appearance::default();
    let Some(mut connection) = subscribe(connection) else {
        deliver(appearance);
        return;
    };
    for key in [COLOR_SCHEME, ACCENT_COLOR, CONTRAST] {
        if let Some(setting) = connection.read_settled(key) {
            appearance.update(setting);
        }
    }
    for change in connection.pending_changes() {
        appearance.update(change);
    }
    deliver(appearance);
    while let Some(change) = connection.wait_for_changed() {
        if appearance.update(change) {
            deliver(appearance);
        }
    }
}

fn run_motion(connection: Option<dbus::Connection>, mut deliver: impl FnMut(bool)) {
    let Some(mut connection) = subscribe(connection) else {
        return;
    };
    if let Some(Setting::Motion(value)) = connection.read_settled(REDUCED_MOTION) {
        deliver(reduced_of(value));
    }
    while let Some(change) = connection.wait_for_changed() {
        if let Setting::Motion(value) = change {
            deliver(reduced_of(value));
        }
    }
}

/// The scheme a portal value names. A value of one is a dark preference;
/// anything else, including an unknown value, is no preference, which the
/// specification says to treat as zero, and which paints light here.
fn scheme_of(value: u32) -> ColorScheme {
    if value == 1 {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

/// Whether a portal value asks for reduced motion. A value of one does.
/// Anything else, including an unknown value, is no preference, which the
/// specification says to treat as zero.
fn reduced_of(value: u32) -> bool {
    value == 1
}

#[cfg(test)]
#[path = "color_scheme_tests.rs"]
mod tests;
