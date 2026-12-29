//! Windows on a compositor of another family, which leaves the frame of a window to the
//! app and has no protocol for a program that lists windows or plays an input device.
//!
//! It takes its input devices and the scale of its monitor over the message bus.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::export::serde::Serialize;
use zbus::zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value};

use crate::keys::{A, skip_to};
use crate::linux::{Check, this};
use crate::server::{
    Client, Server, connect, private, private_dir, required, start_bus, version, wait_for,
};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_window_on_mutter_takes_the_mouse_the_keys_and_its_states",
        a_window_on_mutter_takes_the_mouse_the_keys_and_its_states,
    ),
    (
        "a_person_moves_maximizes_and_closes_a_window_on_mutter_by_its_frame",
        a_person_moves_maximizes_and_closes_a_window_on_mutter_by_its_frame,
    ),
    (
        "a_person_resizes_a_window_on_mutter_by_its_shadow",
        a_person_resizes_a_window_on_mutter_by_its_shadow,
    ),
    (
        "a_menu_on_mutter_takes_the_keys_and_closes_with_a_press_elsewhere",
        a_menu_on_mutter_takes_the_keys_and_closes_with_a_press_elsewhere,
    ),
    (
        "a_window_on_mutter_follows_the_scale_of_its_monitor",
        a_window_on_mutter_follows_the_scale_of_its_monitor,
    ),
];

/// The compositor's version in the checks that may not skip.
const COMPOSITOR: &str = "mutter 51.2";

/// The size of its only monitor.
const MONITOR: (i32, i32) = (1280, 720);

/// The middle of the monitor, where it puts the first window.
const MIDDLE: (i32, i32) = (MONITOR.0 / 2, MONITOR.1 / 2);

/// Longer than it animates a window that opens or changes its size. A click goes by what
/// it draws, so one before that can miss the window.
const ANIMATION: Duration = Duration::from_millis(500);

const ESCAPE: u32 = 1;
const SHIFT: u32 = 42;
const SUPER: u32 = 125;
const LEFT: u32 = 105;

/// The modes and the name of a monitor, and the numbers of its state.
type Monitor = (
    (String, String, String, String),
    Vec<(
        String,
        i32,
        i32,
        f64,
        f64,
        Vec<f64>,
        HashMap<String, OwnedValue>,
    )>,
    HashMap<String, OwnedValue>,
);

/// A headless session of the compositor, with a pointer and a keyboard.
struct Mutter {
    _compositor: Server,
    _bus: Server,
    bus: Connection,
    /// What moves the pointer and presses the keys.
    remote: OwnedObjectPath,
    dir: PathBuf,
}

impl Mutter {
    /// Starts the compositor that `SMUDGE_MUTTER` names. Its seat has no keyboard before
    /// the first key, so one is pressed here.
    ///
    /// # Errors
    ///
    /// Returns what is missing.
    fn start(name: &str) -> Result<Mutter, String> {
        let program = std::env::var("SMUDGE_MUTTER").unwrap_or_else(|_| String::from("mutter"));
        let dir = private_dir(name);
        let version = version(&program, &dir)?;
        if required() && version.trim() != COMPOSITOR {
            return Err(format!("{COMPOSITOR} is needed, not {version}"));
        }
        let server = start_bus(&dir)?;
        let mut compositor = Command::new(&program);
        let monitor = format!("{}x{}", MONITOR.0, MONITOR.1);
        compositor.args(["--headless", "--no-x11", "--wayland-display", "wayland-0"]);
        compositor.args(["--virtual-monitor", &monitor]);
        let compositor = Server::start(&compositor, &[], &dir, "compositor.log")?;
        connect(dir.join("wayland-0"))
            .ok_or_else(|| format!("{program} takes no connection, see {}", dir.display()))?;
        let address = format!("unix:path={}", dir.join("bus").display());
        let bus = Builder::address(address.as_str()).and_then(Builder::build);
        let bus = bus.map_err(|error| error.to_string())?;
        let remote = wait_for(|| {
            let made = bus.call_method(
                Some("org.gnome.Mutter.RemoteDesktop"),
                "/org/gnome/Mutter/RemoteDesktop",
                Some("org.gnome.Mutter.RemoteDesktop"),
                "CreateSession",
                &(),
            );
            made.ok()?.body().deserialize().ok()
        });
        let session = Mutter {
            _compositor: compositor,
            _bus: server,
            bus,
            remote: remote.ok_or("the compositor takes no input devices")?,
            dir,
        };
        session.remote("Start", &());
        session.keys(&[SHIFT]);
        session.point(MIDDLE);
        Ok(session)
    }

    /// Calls `method` of the input devices.
    fn remote<B: Serialize + DynamicType>(&self, method: &str, body: &B) {
        let called = self.bus.call_method(
            Some("org.gnome.Mutter.RemoteDesktop"),
            &self.remote,
            Some("org.gnome.Mutter.RemoteDesktop.Session"),
            method,
            body,
        );
        called.unwrap_or_else(|error| panic!("{method} fails: {error}"));
    }

    /// Moves the pointer to `at` from the corner, where the monitor stops it.
    fn point(&self, at: (i32, i32)) {
        for (x, y) in [(-2 * MONITOR.0, -2 * MONITOR.1), at] {
            self.nudge(x, y);
        }
    }

    /// Moves the pointer by a way.
    fn nudge(&self, x: i32, y: i32) {
        self.remote("NotifyPointerMotionRelative", &(f64::from(x), f64::from(y)));
    }

    /// Presses or releases the primary button.
    fn press(&self, pressed: bool) {
        self.remote("NotifyPointerButton", &(0x110, pressed));
    }

    /// Clicks at `at`.
    fn click(&self, at: (i32, i32)) {
        self.point(at);
        self.press(true);
        self.press(false);
    }

    /// Presses the keys that Linux numbers `codes` together, and releases them.
    fn keys(&self, codes: &[u32]) {
        for code in codes {
            self.remote("NotifyKeyboardKeycode", &(*code, true));
        }
        for code in codes.iter().rev() {
            self.remote("NotifyKeyboardKeycode", &(*code, false));
        }
    }

    /// Gives the monitor another `scale`.
    fn scale(&self, scale: f64) {
        let place = "org.gnome.Mutter.DisplayConfig";
        let path = "/org/gnome/Mutter/DisplayConfig";
        let state = self
            .bus
            .call_method(Some(place), path, Some(place), "GetCurrentState", &());
        let state = state.expect("the compositor tells of its monitors");
        type Logical = (
            i32,
            i32,
            f64,
            u32,
            bool,
            Vec<(String, String, String, String)>,
            HashMap<String, OwnedValue>,
        );
        type State = (u32, Vec<Monitor>, Vec<Logical>, HashMap<String, OwnedValue>);
        let body = state.body();
        let (serial, monitors, ..): State = body.deserialize().expect("a state");
        let (name, modes, _) = &monitors[0];
        let none = HashMap::<&str, Value<'_>>::new;
        let shown = vec![(&name.0, &modes[0].0, none())];
        let logical = vec![(0, 0, scale, 0_u32, true, shown)];
        let applied = self.bus.call_method(
            Some(place),
            path,
            Some(place),
            "ApplyMonitorsConfig",
            &(serial, 1_u32, logical, none()),
        );
        applied.expect("the monitor takes the scale");
    }

    /// Starts the client `name` in the session, and waits until its window `window`
    /// has the keyboard and is as large as it gets.
    fn client(&self, name: &str, window: &str) -> Client {
        let mut command = private(&this(name), &self.dir);
        command.env("WAYLAND_DISPLAY", "wayland-0");
        let client = Client::start(command);
        for focused in [false, true] {
            skip_to(&client, &format!("{window} focused {focused}"));
        }
        thread::sleep(ANIMATION);
        client
    }
}

fn a_window_on_mutter_takes_the_mouse_the_keys_and_its_states() -> Result<(), String> {
    let session = Mutter::start("mutter-states")?;
    let mut client = session.client("first-usual", "plain");
    session.click(MIDDLE);
    skip_to(&client, "plain clicked");
    session.keys(&[A]);
    skip_to(&client, "plain key 'a'");
    for (line, state) in [
        ("maximize plain", "plain is maximized"),
        ("maximize plain", "plain is itself"),
        ("cover plain true", "plain is fullscreen"),
        ("cover plain false", "plain is itself"),
        ("hide plain", "plain focused false"),
        ("show plain", "plain focused true"),
    ] {
        client.say(line);
        skip_to(&client, state);
    }
    session.keys(&[SUPER, LEFT]);
    skip_to(&client, "plain tiles top bottom left");
    thread::sleep(ANIMATION);
    session.click((20, MIDDLE.1));
    skip_to(&client, "plain clicked");
    client.say("open dialog plain");
    for focused in [false, true] {
        skip_to(&client, &format!("dialog focused {focused}"));
    }
    session.keys(&[A]);
    skip_to(&client, "dialog key 'a'");
    client.say("close dialog");
    skip_to(&client, "plain focused true");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

/// The compositor keeps the keyboard and the mouse for as long as it moves the window.
fn a_person_moves_maximizes_and_closes_a_window_on_mutter_by_its_frame() -> Result<(), String> {
    const BAR: (i32, i32) = (MIDDLE.0, MIDDLE.1 - 85);
    let session = Mutter::start("mutter-frame")?;
    let mut client = session.client("first-usual", "plain");
    session.point(BAR);
    session.press(true);
    for _ in 0..10 {
        session.nudge(-30, 20);
        thread::sleep(Duration::from_millis(10));
    }
    session.press(false);
    for focused in [false, true] {
        skip_to(&client, &format!("plain focused {focused}"));
    }
    let moved = |x: i32, y: i32| (MIDDLE.0 - 300 + x, MIDDLE.1 + 200 + y);
    session.click(moved(0, 0));
    skip_to(&client, "plain clicked");
    for (bar, state) in [
        (moved(0, -85), "plain is maximized"),
        ((MIDDLE.0, 15), "plain is itself"),
    ] {
        session.click(bar);
        session.press(true);
        session.press(false);
        skip_to(&client, state);
        thread::sleep(ANIMATION);
    }
    session.click(moved(138, -85));
    let ended = wait_for(|| client.has_ended().then_some(()));
    assert!(ended.is_some(), "the window stays open");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_person_resizes_a_window_on_mutter_by_its_shadow() -> Result<(), String> {
    let session = Mutter::start("mutter-shadow")?;
    let client = session.client("first-usual", "plain");
    session.point((MIDDLE.0 - 150 - 6, MIDDLE.1));
    session.press(true);
    for _ in 0..10 {
        session.nudge(-5, 0);
        thread::sleep(Duration::from_millis(10));
    }
    session.press(false);
    thread::sleep(ANIMATION);
    session.click((MIDDLE.0 - 150 - 40, MIDDLE.1));
    skip_to(&client, "plain clicked");
    session.click((MIDDLE.0 + 150 - 10, MIDDLE.1));
    skip_to(&client, "plain clicked");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_menu_on_mutter_takes_the_keys_and_closes_with_a_press_elsewhere() -> Result<(), String> {
    let session = Mutter::start("mutter-menu")?;
    let mut client = session.client("window-menus", "root");
    let menu = |client: &mut Client| {
        client.say("on up open menu root below 10 4 40 20 100 60 grab");
        client.say("ready");
        skip_to(client, "ready");
        session.click(MIDDLE);
        skip_to(client, "root focused false");
        session.keys(&[A]);
        skip_to(client, "menu key 'a'");
    };
    menu(&mut client);
    session.keys(&[ESCAPE]);
    skip_to(&client, "menu is Closed");
    skip_to(&client, "root focused true");
    menu(&mut client);
    session.click((20, 20));
    skip_to(&client, "menu is Closed");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_window_on_mutter_follows_the_scale_of_its_monitor() -> Result<(), String> {
    let session = Mutter::start("mutter-scale")?;
    let mut client = session.client("first-usual", "plain");
    session.scale(1.25);
    client.say("scale plain");
    skip_to(&client, "plain at 1.25");
    session.click((MIDDLE.0 * 4 / 5, MIDDLE.1 * 4 / 5));
    skip_to(&client, "plain clicked");
    session.scale(1.0);
    skip_to(&client, "plain at 1");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}
