//! What a screen reader gets of the windows, over a message bus that belongs to the
//! check. The check itself is the service that the adapters look for, and the reader.

use std::cell::RefCell;
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use crate::wayland::lock;
use smudge_core::element::Element;
use smudge_core::geometry::{Rect, Size};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::{Announcer, Politeness};
use smudge_core::style::{pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, Output, PopupPlace, SurfaceRole, WindowAttributes};
use smudge_platform::{RendererChoice, RunUntil, WindowOptions, run_with};
use smudge_text::{TextInputExt, label, text_input};
use smudge_widgets::{FieldExt, button, column, field, hyperlink, radio_group, separator};
use wayland_server::protocol::wl_keyboard::KeyState;
use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Structure};
use zbus::{MatchRule, Message, interface, message};

use crate::keys::{KEYMAP, QUIET, send_keymap, skip_to};
use crate::layers::{PLAIN, answers, exit, hidden, listen_for, offer, shown, strip};
use crate::linux::{Check, this};
use crate::locks::{cover_on, covered, enter, key, note, within};
use crate::scripted::Scripted;
use crate::server::{Client, PATIENCE, Server, Wayland, wait_for};
use crate::toplevels::gone;

/// The checks of this module.
pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_reader_reads_the_windows_of_a_shell_and_presses_there",
        a_reader_reads_the_windows_of_a_shell_and_presses_there,
    ),
    (
        "a_reader_follows_the_keyboard_from_window_to_window",
        a_reader_follows_the_keyboard_from_window_to_window,
    ),
    (
        "a_hidden_window_is_not_read_until_it_shows",
        a_hidden_window_is_not_read_until_it_shows,
    ),
    (
        "the_lock_screen_is_read_until_the_session_is_unlocked",
        the_lock_screen_is_read_until_the_session_is_unlocked,
    ),
    (
        "nothing_behind_the_lock_is_read",
        nothing_behind_the_lock_is_read,
    ),
    (
        "what_a_reader_asked_before_the_lock_does_nothing_after_it",
        what_a_reader_asked_before_the_lock_does_nothing_after_it,
    ),
    (
        "a_reader_can_unlock_and_never_hears_the_password",
        a_reader_can_unlock_and_never_hears_the_password,
    ),
    (
        "a_shell_is_read_only_while_accessibility_is_on",
        a_shell_is_read_only_while_accessibility_is_on,
    ),
    #[cfg(feature = "x11")]
    (
        "a_form_reads_the_same_in_an_x11_window",
        a_form_reads_the_same_in_an_x11_window,
    ),
    (
        "a_shell_without_a_message_bus_says_nothing_of_it",
        a_shell_without_a_message_bus_says_nothing_of_it,
    ),
    (
        "a_form_reads_the_same_beside_a_strip",
        a_form_reads_the_same_beside_a_strip,
    ),
];

const A: u32 = 30;
const Q: u32 = 16;

/// What the service numbers the roles.
const FRAME: u32 = 23;
const PASSWORD: u32 = 40;

/// The bits of the states of a node.
const ACTIVE: u32 = 1 << 1;
const FOCUSED: u32 = 1 << 12;

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const NODE: &str = "org.a11y.atspi.Accessible";

/// An object on the bus: whose it is, and where it is there.
type Address = (String, OwnedObjectPath);

/// Names the bus of the applications, which is the same one here.
struct Bus(String);

#[interface(name = "org.a11y.Bus")]
impl Bus {
    fn get_address(&self) -> &str {
        &self.0
    }
}

/// Whether the desktop has accessibility on.
struct Status(bool);

#[interface(name = "org.a11y.Status")]
impl Status {
    #[zbus(property)]
    fn is_enabled(&self) -> bool {
        self.0
    }

    #[zbus(property)]
    fn screen_reader_enabled(&self) -> bool {
        self.0
    }
}

/// Where the applications say that they are there.
struct Registry(Sender<Address>);

#[interface(name = "org.a11y.atspi.Socket")]
impl Registry {
    fn embed(&self, plug: Address, #[zbus(connection)] bus: &zbus::Connection) -> (Address,) {
        let _ = self.0.send(plug);
        let name = bus.unique_name().expect("a name on the bus").to_string();
        let root = OwnedObjectPath::try_from(ROOT).expect("a path");
        ((name, root),)
    }
}

/// What a node says of itself.
#[derive(Clone, Debug, PartialEq)]
struct Node {
    depth: usize,
    role: u32,
    name: String,
    states: Vec<u32>,
    /// Where it is in its window, and how large.
    bounds: Option<(i32, i32, i32, i32)>,
    text: Option<String>,
}

impl Node {
    fn is(&self, state: u32) -> bool {
        self.states.first().is_some_and(|bits| bits & state != 0)
    }
}

/// The service and the reader of a check.
struct Reader {
    bus: Connection,
    plugs: Receiver<Address>,
    events: Receiver<String>,
    app: Option<Address>,
}

impl Reader {
    /// Starts on the bus of `socket`, on a desktop that has accessibility `on`.
    fn start(socket: &Path, on: bool) -> Reader {
        let address = format!("unix:path={}", socket.display());
        let (sender, plugs) = channel();
        let bus = Builder::address(address.as_str())
            .and_then(|bus| {
                bus.method_timeout(PATIENCE)
                    .serve_at("/org/a11y/bus", Bus(address.clone()))?
                    .serve_at("/org/a11y/bus", Status(on))?
                    .serve_at(ROOT, Registry(sender))?
                    .name("org.a11y.Bus")?
                    .name("org.a11y.atspi.Registry")?
                    .build()
            })
            .expect("the bus takes the service");
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .path_namespace("/org/a11y/atspi/accessible")
            .expect("a path")
            .build();
        let heard = MessageIterator::for_match_rule(rule, &bus, Some(4096));
        let heard = heard.expect("the bus takes the rule");
        let (tell, events) = channel();
        thread::spawn(move || {
            for message in heard.map_while(Result::ok) {
                let (header, body) = (message.header(), message.body());
                let what = header.member().map(ToString::to_string);
                let body = body.deserialize::<Structure<'_>>();
                let line = format!("{} {body:?}", what.unwrap_or_default());
                if tell.send(line).is_err() {
                    return;
                }
            }
        });
        Reader {
            bus,
            plugs,
            events,
            app: None,
        }
    }

    /// Turns the accessibility of the desktop `on` or off.
    fn turn(&self, on: bool) {
        let server = self.bus.object_server();
        let status = server.interface::<_, Status>("/org/a11y/bus");
        let status = status.expect("the check serves it");
        status.get_mut().0 = on;
        let emitter: &SignalEmitter<'_> = status.signal_emitter();
        zbus::block_on(status.get().is_enabled_changed(emitter)).expect("the bus is there");
    }

    /// Asks `node` for `what`, with `arguments` if it takes any.
    fn ask(
        &self,
        (name, path): &Address,
        interface: &str,
        what: &str,
        arguments: Option<Structure<'_>>,
    ) -> zbus::Result<Message> {
        let (name, interface) = (Some(name.as_str()), Some(interface));
        match arguments {
            Some(all) => self.bus.call_method(name, path, interface, what, &all),
            None => self.bus.call_method(name, path, interface, what, &()),
        }
    }

    /// Returns the nodes right below `node`.
    fn children(&self, node: &Address) -> zbus::Result<Vec<Address>> {
        let answer = self.ask(node, NODE, "GetChildren", None)?;
        answer.body().deserialize()
    }

    /// Adds `node` and everything below it to `nodes`.
    fn walk(
        &self,
        node: &Address,
        depth: usize,
        nodes: &mut Vec<(Address, Node)>,
    ) -> zbus::Result<()> {
        let interfaces = self.ask(node, NODE, "GetInterfaces", None)?;
        let interfaces: Vec<String> = interfaces.body().deserialize()?;
        let has = |name: &str| interfaces.iter().any(|one| one == name);
        let properties = "org.freedesktop.DBus.Properties";
        let name = self.ask(node, properties, "Get", Some((NODE, "Name").into()))?;
        let name: OwnedValue = name.body().deserialize()?;
        let (component, texts) = ("org.a11y.atspi.Component", "org.a11y.atspi.Text");
        let bounds = if has(component) {
            let bounds = self.ask(node, component, "GetExtents", Some((1_u32,).into()))?;
            Some(bounds.body().deserialize::<((i32, i32, i32, i32),)>()?.0)
        } else {
            None
        };
        let text = if has(texts) {
            let text = self.ask(node, texts, "GetText", Some((0_i32, -1_i32).into()))?;
            Some(text.body().deserialize()?)
        } else {
            None
        };
        let one = Node {
            depth,
            role: self
                .ask(node, NODE, "GetRole", None)?
                .body()
                .deserialize()?,
            name: String::try_from(name).map_err(zbus::Error::from)?,
            states: self
                .ask(node, NODE, "GetState", None)?
                .body()
                .deserialize()?,
            bounds,
            text,
        };
        nodes.push((node.clone(), one));
        for child in self.children(node)? {
            self.walk(&child, depth + 1, nodes)?;
        }
        Ok(())
    }

    /// Returns every node of the app below its windows, with those. Nothing comes back
    /// while the app is not there or changes in the meantime.
    fn read(&mut self) -> Option<Vec<(Address, Node)>> {
        if let Some(app) = self.plugs.try_iter().last() {
            self.app = Some(app);
        }
        let app = self.app.as_ref()?;
        let mut nodes = Vec::new();
        for window in self.children(app).ok()? {
            self.walk(&window, 0, &mut nodes).ok()?;
        }
        Some(nodes)
    }

    /// Waits until `found` finds what it looks for in the nodes of the app.
    fn wait<T>(&mut self, missing: &str, found: impl Fn(&[(Address, Node)]) -> Option<T>) -> T {
        let mut last = None;
        let answer = wait_for(|| {
            let nodes = self.read()?;
            let answer = found(&nodes);
            last = Some(nodes);
            answer
        });
        answer.unwrap_or_else(|| panic!("{missing} in {last:#?}"))
    }

    /// Waits until the app has windows with exactly these `names`, in any order.
    fn windows(&mut self, names: &[&str]) {
        let mut names = names.to_vec();
        names.sort_unstable();
        self.wait(&format!("no windows {names:?}"), |nodes| {
            let windows = nodes.iter().filter(|(_, node)| node.depth == 0);
            let mut each: Vec<_> = windows
                .inspect(|(_, node)| assert_eq!(node.role, FRAME, "{node:?}"))
                .map(|(_, node)| node.name.as_str())
                .collect();
            each.sort_unstable();
            (each == names).then_some(())
        });
    }

    /// Waits until the app has a node called `name` that can be pressed.
    fn button(&mut self, name: &str) -> Address {
        self.wait(&format!("no {name}"), |nodes| {
            let mut each = nodes.iter().filter(|(_, node)| node.depth > 0);
            let (address, _) = each.find(|(_, node)| node.name == name)?;
            Some(address.clone())
        })
    }

    /// Presses `button`, and returns whether the app took that.
    fn press(&self, button: &Address) -> zbus::Result<bool> {
        let first = Some((0_i32,).into());
        let answer = self.ask(button, "org.a11y.atspi.Action", "DoAction", first)?;
        answer.body().deserialize()
    }

    /// Returns what the app told on its own since the last call.
    fn heard(&self) -> Vec<String> {
        self.events.try_iter().collect()
    }
}

/// Starts a bus, a reader on it and the shell of this module on `compositor`.
fn start(compositor: &Scripted, on: bool) -> Result<(Server, Reader, Client), String> {
    let bus = compositor.start_bus()?;
    let reader = Reader::start(&compositor.bus(), on);
    let mut client = Client::start(compositor.client(&this("readable")));
    shown(compositor, 0);
    answers(compositor, &mut client);
    Ok((bus, reader, client))
}

/// Opens the window with the notes, which is the surface numbered 1.
fn open_notes(compositor: &Scripted, client: &mut Client) {
    client.say("notes");
    shown(compositor, 1);
}

fn a_reader_reads_the_windows_of_a_shell_and_presses_there() -> Result<(), String> {
    let compositor = Scripted::start("read", offer(&[PLAIN]));
    let (_bus, mut reader, mut client) = start(&compositor, true)?;
    reader.windows(&["Shelf"]);
    open_notes(&compositor, &mut client);
    client.say("choices");
    shown(&compositor, 2);
    reader.windows(&["Shelf", "Notes", "Choices"]);
    for name in ["Start", "Save", "Pick"] {
        let button = reader.button(name);
        assert!(reader.press(&button).expect("the button is there"));
        skip_to(&client, &format!("pressed {name}"));
    }
    client.say("rename");
    reader.windows(&["Shelf", "Older notes", "Choices"]);
    reader.heard();
    client.say("announce");
    let spoken = wait_for(|| {
        let heard = reader.heard();
        heard
            .iter()
            .any(|one| one.contains("3 notes"))
            .then_some(())
    });
    assert!(spoken.is_some(), "no announcement");
    assert!(client.finish());
    Ok(())
}

/// Waits for the client `form-window` or `form-beside`, and returns its nodes.
fn read_form(reader: &mut Reader) -> Vec<(Address, Node)> {
    reader.wait("no form with the focus", |nodes| {
        let (windows, fields) = focused(nodes);
        (windows == ["Form"] && fields == ["Name"]).then(|| nodes.to_vec())
    })
}

/// Returns the names of the windows and of the nodes that have the focus.
fn focused(nodes: &[(Address, Node)]) -> (Vec<&str>, Vec<&str>) {
    let named = |state| {
        let each = nodes.iter().filter(move |(_, node)| node.is(state));
        each.map(|(_, node)| node.name.as_str()).collect()
    };
    (named(ACTIVE), named(FOCUSED))
}

fn a_reader_follows_the_keyboard_from_window_to_window() -> Result<(), String> {
    let compositor = Scripted::start("reads-focus", offer(&[PLAIN]));
    let (_bus, mut reader, mut client) = start(&compositor, true)?;
    open_notes(&compositor, &mut client);
    reader.windows(&["Shelf", "Notes"]);
    let none = |nodes: &[(Address, Node)]| (focused(nodes) == (vec![], vec![])).then_some(());
    reader.wait("somebody has the focus", none);
    let steps = [(1, "Notes", "Save"), (0, "Shelf", "Start")];
    for (at, window, button) in steps {
        compositor.with(move |desk| {
            desk.type_at(at, |keyboard, surface| {
                keyboard.enter(1, surface, Vec::new());
            });
        });
        reader.wait(&format!("no focus on {button}"), |nodes| {
            (focused(nodes) == (vec![window], vec![button])).then_some(())
        });
        compositor.with(move |desk| {
            desk.type_at(at, |keyboard, surface| keyboard.leave(2, surface));
        });
        reader.wait("the focus stays", none);
    }
    assert!(client.finish());
    Ok(())
}

fn a_hidden_window_is_not_read_until_it_shows() -> Result<(), String> {
    let compositor = Scripted::start("reads-hidden", offer(&[PLAIN]));
    let (_bus, mut reader, mut client) = start(&compositor, true)?;
    open_notes(&compositor, &mut client);
    let mut hides = |client: &mut Client, at, (name, button): (&str, &str), left: &[&str]| {
        let old = reader.button(button);
        client.say(&format!("hide {name}"));
        gone(&compositor, at);
        reader.windows(left);
        assert!(reader.press(&old).is_err(), "nobody sees {button}");
        let next = compositor.with(|desk| desk.surfaces.len());
        client.say(&format!("show {name}"));
        shown(&compositor, next);
        let new = reader.button(button);
        assert!(reader.press(&new).expect("the button is there"));
    };
    hides(&mut client, 1, ("notes", "Save"), &["Shelf"]);
    skip_to(&client, "pressed Save");
    hides(&mut client, 0, ("app", "Start"), &["Notes"]);
    skip_to(&client, "pressed Start");
    assert!(client.finish());
    Ok(())
}

/// The app cannot hide what covers a monitor, so that goes only with the lock.
fn the_lock_screen_is_read_until_the_session_is_unlocked() -> Result<(), String> {
    let compositor = Scripted::start("reads-cover", offer(&[PLAIN]));
    let (_bus, mut reader, mut client) = start(&compositor, true)?;
    let mut old = None;
    for _ in 0..2 {
        client.say("lock");
        skip_to(&client, "Locked");
        reader.windows(&["Locked PLAIN-1"]);
        client.say("hide cover");
        answers(&compositor, &mut client);
        reader.windows(&["Locked PLAIN-1"]);
        let button = reader.button("Unlock");
        assert_ne!(old.as_ref(), Some(&button));
        assert!(reader.press(&button).expect("the button is there"));
        skip_to(&client, "Unlocked");
        reader.windows(&["Shelf"]);
        assert!(reader.press(&button).is_err(), "nobody sees the button");
        old = Some(button);
    }
    assert!(client.finish());
    Ok(())
}

fn nothing_behind_the_lock_is_read() -> Result<(), String> {
    let compositor = Scripted::start("reads-behind", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let (_bus, mut reader, mut client) = start(&compositor, true)?;
    open_notes(&compositor, &mut client);
    let old = reader.button("Save");
    client.say("lock");
    covered(&compositor, 1);
    reader.windows(&["Shelf", "Notes", "Locked PLAIN-1"]);
    compositor.with(|desk| desk.grant(0));
    skip_to(&client, "Locked");
    answers(&compositor, &mut client);
    reader.windows(&["Locked PLAIN-1"]);
    assert!(reader.press(&old).is_err(), "the button is behind the lock");
    let describes = "org.freedesktop.DBus.Introspectable";
    let left = wait_for(|| {
        let answer = reader.ask(&old, describes, "Introspect", None);
        answer.is_err().then_some(())
    });
    assert!(left.is_some(), "the button stays on the bus");

    thread::sleep(QUIET);
    reader.heard();
    client.say("announce");
    client.say("rename");
    client.say("hide notes");
    gone(&compositor, 1);
    client.say("show notes");
    shown(&compositor, 3);
    thread::sleep(QUIET);
    reader.windows(&["Locked PLAIN-1"]);
    let heard = reader.heard();
    assert!(!heard.iter().any(|one| one.contains("notes")), "{heard:#?}");
    assert_eq!(answers(&compositor, &mut client), [""; 0]);

    compositor.with(|desk| {
        desk.type_at(3, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
    });
    client.say("unlock");
    skip_to(&client, "Unlocked");
    reader.windows(&["Shelf", "Older notes"]);
    reader.wait("the focus does not come back", |nodes| {
        (focused(nodes) == (vec!["Older notes"], vec!["Save"])).then_some(())
    });
    let button = reader.button("Save");
    assert!(reader.press(&button).expect("the button is there"));
    skip_to(&client, "pressed Save");
    assert!(client.finish());
    Ok(())
}

fn what_a_reader_asked_before_the_lock_does_nothing_after_it() -> Result<(), String> {
    let compositor = Scripted::start("asked-before", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let (_bus, mut reader, mut client) = start(&compositor, true)?;
    open_notes(&compositor, &mut client);
    let button = reader.button("Save");
    client.say("lock");
    covered(&compositor, 1);
    answers(&compositor, &mut client);
    client.say("wait");
    skip_to(&client, "waits");
    assert!(reader.press(&button).expect("the button is there still"));
    compositor.with(|desk| desk.grant(0));
    let (heard, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {heard:#?}");
    assert_eq!(heard, [""; 0]);
    assert_eq!(answers(&compositor, &mut client), [""; 0]);
    client.say("unlock");
    skip_to(&client, "Unlocked");
    thread::sleep(QUIET);
    assert_eq!(answers(&compositor, &mut client), [""; 0]);
    assert!(client.finish());
    Ok(())
}

fn a_reader_can_unlock_and_never_hears_the_password() -> Result<(), String> {
    let compositor = Scripted::start("reads-lock", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    send_keymap(&compositor, KEYMAP);
    let (_bus, mut reader, mut client) = start(&compositor, true)?;
    client.say("lock");
    covered(&compositor, 1);
    reader.button("Unlock");
    compositor.with(|desk| desk.grant(0));
    skip_to(&client, "Locked");
    reader.windows(&["Locked PLAIN-1"]);
    compositor.with(|desk| {
        let at = cover_on(desk, "PLAIN-1");
        desk.type_at(at, enter(0));
        for code in [Q, A, A] {
            desk.type_at(at, key(code, KeyState::Pressed));
            desk.type_at(at, key(code, KeyState::Released));
        }
    });
    skip_to(&client, "typed 3");
    let bullets = "\u{2022}".repeat(3);
    let nodes = reader.wait("not three characters", |nodes| {
        let mut each = nodes.iter().filter(|(_, node)| node.role == PASSWORD);
        let (_, field) = each.next()?;
        (field.text.as_deref() == Some(bullets.as_str()) && field.is(FOCUSED))
            .then(|| nodes.to_vec())
    });
    thread::sleep(QUIET);
    let heard = reader.heard();
    let told = |what: &str| heard.iter().any(|one| one.contains(what));
    assert!(told("\u{2022}"), "nobody hears that there is more text");
    for secret in ["q", "a", "qa", "aa", "qaa"] {
        assert!(!told(&format!("Str({secret:?})")), "{heard:#?}");
    }
    for (_, node) in &nodes {
        let known = ["Locked PLAIN-1", "Password", "Unlock", &bullets, ""];
        let mut says = [Some(&node.name), node.text.as_ref()].into_iter().flatten();
        assert!(says.all(|one| known.contains(&one.as_str())), "{node:?}");
    }
    let unlock = reader.button("Unlock");
    assert!(reader.press(&unlock).expect("the button is there"));
    skip_to(&client, "Unlocked");
    reader.windows(&["Shelf"]);
    assert!(client.finish());
    Ok(())
}

fn a_shell_is_read_only_while_accessibility_is_on() -> Result<(), String> {
    let compositor = Scripted::start("reads-later", offer(&[PLAIN]));
    let (_bus, mut reader, client) = start(&compositor, false)?;
    thread::sleep(QUIET);
    assert!(reader.read().is_none(), "the app is on the bus");
    reader.turn(true);
    let button = reader.button("Start");
    reader.turn(false);
    let ended = wait_for(|| reader.press(&button).is_err().then_some(()));
    assert!(ended.is_some(), "the button is there still");
    reader.turn(true);
    let button = reader.button("Start");
    assert!(reader.press(&button).expect("the button is there"));
    skip_to(&client, "pressed Start");
    assert!(client.finish());
    Ok(())
}

fn a_shell_without_a_message_bus_says_nothing_of_it() -> Result<(), String> {
    for ends in [false, true] {
        let compositor = Scripted::start("no-bus", offer(&[PLAIN]));
        let mut parts = None;
        if ends {
            let bus = compositor.start_bus()?;
            parts = Some((bus, Reader::start(&compositor.bus(), true)));
        }
        let errors = compositor.write("errors", b"");
        let log = std::fs::File::create(&errors).expect("the directory is writable");
        let mut command = compositor.client(&this("readable"));
        command.stderr(log);
        let mut client = Client::start(command);
        answers(&compositor, &mut client);
        if let Some((bus, mut reader)) = parts {
            reader.button("Start");
            drop(bus);
            thread::sleep(QUIET);
        }
        open_notes(&compositor, &mut client);
        client.say("announce");
        client.say("hide notes");
        gone(&compositor, 1);
        client.say("show notes");
        shown(&compositor, 2);
        answers(&compositor, &mut client);
        assert!(client.finish());
        let errors = std::fs::read_to_string(&errors).expect("the file is there");
        assert_eq!(errors, "", "the bus ends: {ends}");
    }
    Ok(())
}

fn a_form_reads_the_same_beside_a_strip() -> Result<(), String> {
    let mut read = Vec::new();
    for name in ["form-window", "form-beside"] {
        let session = Wayland::start(name, &[("zwlr_layer_shell_v1", 4)])?;
        let mut reader = Reader::start(&session.bus(), true);
        let client = Client::start(session.client(&this(name)));
        let nodes = read_form(&mut reader);
        read.push(nodes.into_iter().map(|(_, node)| node).collect::<Vec<_>>());
        assert!(client.finish());
    }
    assert!(read[0].len() > 10, "{:#?}", read[0]);
    assert_eq!(read[0], read[1]);
    Ok(())
}

#[cfg(feature = "x11")]
fn a_form_reads_the_same_in_an_x11_window() -> Result<(), String> {
    use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt as _};

    let session = Wayland::start("form-here", &[("zwlr_layer_shell_v1", 4)])?;
    let mut reader = Reader::start(&session.bus(), true);
    let client = Client::start(session.client(&this("form-window")));
    let expected = read_form(&mut reader);
    assert!(client.finish());

    let bare = crate::x11::Bare::start("form-x11")?;
    let mut reader = Reader::start(&bare.bus(), true);
    let client = Client::start(bare.command("form-window"));
    let window = wait_for(|| bare.windows().first().copied());
    let window = window.expect("the window shows");
    bare.focus(window);
    let place = ConfigureWindowAux::new().x(100).y(50);
    bare.connection
        .configure_window(window, &place)
        .expect("the server listens")
        .check()
        .expect("the window is there");
    let nodes = read_form(&mut reader);
    let (field, inside) = nodes
        .iter()
        .find(|(_, node)| node.is(FOCUSED))
        .expect("a field has the focus");
    let (x, y, width, height) = inside.bounds.expect("the field has a place");
    let there = wait_for(|| {
        let component = "org.a11y.atspi.Component";
        let on_screen = Some((0_u32,).into());
        let bounds = reader.ask(field, component, "GetExtents", on_screen).ok()?;
        let bounds: ((i32, i32, i32, i32),) = bounds.body().deserialize().ok()?;
        (bounds.0 == (x + 100, y + 50, width, height)).then_some(())
    });
    assert!(there.is_some(), "the field is elsewhere on the screen");
    let [expected, read] =
        [expected, nodes].map(|nodes| nodes.into_iter().map(|(_, node)| node).collect::<Vec<_>>());
    assert!(expected.len() > 10, "{expected:#?}");
    assert_eq!(read, expected);
    assert!(client.finish());
    Ok(())
}

thread_local! {
    /// What announces news of the notes.
    static NEWS: RefCell<Option<Announcer>> = const { RefCell::new(None) };
}

/// A button that says when it is pressed.
fn says(name: &'static str) -> Element<Panel> {
    panel().child(
        button(name)
            .autofocus()
            .on_press(move || println!("pressed {name}")),
    )
}

/// The lock screen on `output`, with a field for the password.
fn cover(output: Output) -> Element<Panel> {
    note("cover");
    window::set_title(format!("Locked {}", output.name.unwrap_or_default()));
    let password = RwSignal::new(String::new());
    let typed = password.clone();
    RenderEffect::new(move || match typed.get().len() {
        0 => {}
        count => println!("typed {count}"),
    });
    let field = text_input(password).password(true).autofocus();
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(field.accessible_label("Password").width(px(200.0)))
        .child(button("Unlock").on_press(|| {
            let _ = lock::unlock();
        }))
}

/// Does what the `line` says, and returns whether it is one of this module.
fn follow(line: &str) -> bool {
    match line {
        "notes" => within("app", || {
            let attributes = WindowAttributes::new()
                .title("Notes")
                .size(Size::new(300.0, 200.0));
            let announcer = Announcer::new();
            let speaks = announcer.clone();
            window::open(attributes, move || {
                note("notes");
                says("Save").announcer(&speaks)
            });
            NEWS.set(Some(announcer));
        }),
        "choices" => within("app", || {
            let place = PopupPlace::new(Rect::new(0.0, 0.0, 20.0, 20.0));
            let attributes = WindowAttributes::new()
                .title("Choices")
                .role(SurfaceRole::Popup(place));
            window::open(attributes, || says("Pick").width(px(90.0)).height(px(40.0)));
        }),
        "rename" => within("notes", || window::set_title("Older notes")),
        "announce" => NEWS.with_borrow(|news| {
            let news = news.as_ref().expect("the notes are open");
            news.announce("3 notes", Politeness::Polite);
        }),
        "lock" => within("app", || lock::lock(cover).expect("the desk locks")),
        "unlock" => lock::unlock().expect("the session is locked"),
        "wait" => {
            println!("waits");
            thread::sleep(Duration::from_secs(1));
        }
        _ => match line.split_once(' ') {
            Some(("hide", name)) => within(name, || window::set_visible(false)),
            Some(("show", name)) => within(name, || window::set_visible(true)),
            _ => return false,
        },
    }
    true
}

/// A form with a field, a hint, a choice, a button, a text that follows and a link.
fn form() -> Element<Panel> {
    let (name, email) = (
        RwSignal::new(String::from("Ada")),
        RwSignal::new(String::new()),
    );
    let (plan, shows) = (RwSignal::new(0), name.clone());
    column()
        .padding(px(24.0))
        .width(pct(100.0))
        .child(field("Name", text_input(name).autofocus()).width(pct(100.0)))
        .child(
            field("Email", text_input(email))
                .hint("Where we can reach you")
                .error(|| String::from("Enter an address"))
                .width(pct(100.0)),
        )
        .child(separator())
        .child(
            radio_group(plan)
                .option(0, "Free")
                .option(1, "Pro")
                .accessible_label("Plan"),
        )
        .child(button("Submit").on_press(|| {}))
        .child(label(move || format!("Hello {}", shows.get())))
        .child(hyperlink("Compare the plans", || {}))
}

/// Runs the client `name`, if it is one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let window = || {
        WindowAttributes::new()
            .title("Form")
            .size(Size::new(380.0, 455.0))
    };
    let ended = match name {
        "readable" => {
            let options = WindowOptions {
                window: strip().title("Shelf"),
                run_until: RunUntil::Quit,
                ..WindowOptions::default()
            };
            let build = || {
                note("app");
                RenderEffect::new(|| println!("{:?}", lock::state()));
                says("Start")
            };
            run_with(options, build, |_| listen_for(follow))
        }
        "form-window" => {
            let options = WindowOptions {
                window: window(),
                run_until: RunUntil::Quit,
                ..WindowOptions::default()
            };
            run_with(options, form, |_| listen_for(|_| false))
        }
        "form-beside" => {
            let build = move || {
                window::open(window(), form);
                panel()
            };
            run_with(hidden(RendererChoice::Cpu), build, |_| {
                listen_for(|_| false)
            })
        }
        _ => return None,
    };
    Some(exit(ended))
}
