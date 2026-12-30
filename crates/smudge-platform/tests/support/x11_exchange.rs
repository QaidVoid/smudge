//! What an app on an X server and other programs copy, paste, drag and drop.
//!
//! The checks play the other program, also one that breaks every rule.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::clipboard;
use smudge_core::geometry::{Color, Size};
use smudge_core::style::pct;
use smudge_core::widget::panel;
use smudge_core::window::WindowAttributes;
use smudge_platform::run_with;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ChangeWindowAttributesAux,
    ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::drags::CONTENT;
use crate::keys::skip_to;
use crate::layers::{exit, listen_for};
use crate::linux::{Check, this};
use crate::server::{Client, OPTIONAL, PATIENCE, Wayland, wait_for};
use crate::x11::Bare;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "copies_go_between_an_x11_app_and_a_wayland_app",
        copies_go_between_an_x11_app_and_a_wayland_app,
    ),
    (
        "copies_go_through_an_x_server_beside_the_compositor",
        copies_go_through_an_x_server_beside_the_compositor,
    ),
    (
        "text_of_any_length_goes_between_x11_apps",
        text_of_any_length_goes_between_x11_apps,
    ),
    (
        "images_go_between_x11_apps_and_other_programs",
        images_go_between_x11_apps_and_other_programs,
    ),
    (
        "a_slow_image_gives_way_to_a_newer_paste_on_x11",
        a_slow_image_gives_way_to_a_newer_paste_on_x11,
    ),
    (
        "an_x11_app_that_ends_still_gives_all_of_its_image",
        an_x11_app_that_ends_still_gives_all_of_its_image,
    ),
    (
        "an_x11_app_outlives_a_paste_from_a_broken_program",
        an_x11_app_outlives_a_paste_from_a_broken_program,
    ),
    (
        "an_x11_app_gives_what_it_copied_away_as_it_ends",
        an_x11_app_gives_what_it_copied_away_as_it_ends,
    ),
    (
        "files_of_another_program_fall_on_an_x11_window",
        files_of_another_program_fall_on_an_x11_window,
    ),
    (
        "text_of_another_program_falls_on_an_x11_window",
        text_of_another_program_falls_on_an_x11_window,
    ),
    (
        "a_drag_of_an_x11_app_reaches_its_windows_and_another_program",
        a_drag_of_an_x11_app_reaches_its_windows_and_another_program,
    ),
    (
        "every_kind_of_content_goes_from_an_x11_app_to_another_program",
        every_kind_of_content_goes_from_an_x11_app_to_another_program,
    ),
];

/// The title of the window that copies and pastes on X11.
const EXCHANGES: &str = "exchanges";

/// The same client, which takes text that is dropped on it too.
const TAKES_TEXT: &str = "exchanges-text";

/// How long a text is that goes in several parts.
const LONG: usize = 3_000_000;

/// Another program on the server.
struct Other<'a> {
    connection: &'a RustConnection,
    window: Window,
}

impl Other<'_> {
    fn new(bare: &Bare) -> Other<'_> {
        let window = bare.connection.generate_id().expect("a number is free");
        let hears = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        let looks = CreateWindowAux::new()
            .event_mask(hears)
            .override_redirect(1);
        let made = bare.connection.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            bare.root,
            500,
            300,
            100,
            100,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &looks,
        );
        made.expect("the server listens")
            .check()
            .expect("a window opens");
        Other {
            connection: &bare.connection,
            window,
        }
    }

    fn atom(&self, name: &str) -> Atom {
        let atom = self.connection.intern_atom(false, name.as_bytes());
        let atom = atom.expect("the server listens").reply();
        atom.expect("the server has names").atom
    }

    /// Waits for the next event that `picks` takes.
    fn wait<T>(&self, what: &str, picks: impl Fn(Event) -> Option<T>) -> T {
        let found = wait_for(|| {
            self.connection.flush().expect("the server lives");
            while let Some(event) = self.connection.poll_for_event().expect("the server lives") {
                if let Some(found) = picks(event) {
                    return Some(found);
                }
            }
            None
        });
        found.unwrap_or_else(|| panic!("no {what}"))
    }

    fn own(&self, selection: &str) {
        let selection = self.atom(selection);
        let time = x11rb::CURRENT_TIME;
        let own = self
            .connection
            .set_selection_owner(self.window, selection, time);
        own.expect("the server listens")
            .check()
            .expect("the window is there");
    }

    /// Waits until somebody asks for a selection.
    fn asked(&self) -> SelectionRequestEvent {
        self.wait("question", |event| match event {
            Event::SelectionRequest(event) => Some(event),
            _ => None,
        })
    }

    /// Answers `event` with the property that it asks for, or with none.
    fn answer(&self, event: &SelectionRequestEvent, has: bool) {
        let answer = SelectionNotifyEvent {
            response_type: x11rb::protocol::xproto::SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: event.time,
            requestor: event.requestor,
            selection: event.selection,
            target: event.target,
            property: if has { event.property } else { x11rb::NONE },
        };
        let _ = self
            .connection
            .send_event(false, event.requestor, EventMask::NO_EVENT, answer);
        self.connection.flush().expect("the server lives");
    }

    fn put(&self, to: Window, property: Atom, kind: Atom, bytes: &[u8]) {
        let mode = PropMode::REPLACE;
        let _ = self
            .connection
            .change_property8(mode, to, property, kind, bytes);
    }

    fn put_atoms(&self, to: Window, property: Atom, kind: Atom, atoms: &[Atom]) {
        let mode = PropMode::REPLACE;
        let _ = self
            .connection
            .change_property32(mode, to, property, kind, atoms);
    }

    fn numbers(&self, window: Window, property: Atom) -> Vec<u32> {
        let any = AtomEnum::ANY;
        let value = self
            .connection
            .get_property(false, window, property, any, 0, 1024);
        let value = value.expect("the server listens").reply();
        let value = value.expect("the window is there");
        value.value32().into_iter().flatten().collect()
    }

    /// Asks the owner of `selection` for `target`, and returns what came.
    fn ask(&self, selection: &str, target: Atom) -> Option<Vec<u8>> {
        self.ask_into("TAKEN", selection, target)
    }

    /// Does that with `property`, which leaves alone what still comes in another one.
    fn ask_into(&self, property: &str, selection: &str, target: Atom) -> Option<Vec<u8>> {
        let (selection, property) = (self.atom(selection), self.atom(property));
        let time = x11rb::CURRENT_TIME;
        let asked =
            self.connection
                .convert_selection(self.window, selection, target, property, time);
        asked.expect("the server listens");
        let came = self.wait("answer", |event| match event {
            Event::SelectionNotify(event) if event.target == target => Some(event.property),
            _ => None,
        });
        if came == x11rb::NONE {
            return None;
        }
        let any = AtomEnum::ANY;
        let value = self
            .connection
            .get_property(true, self.window, property, any, 0, 1 << 20);
        let value = value.expect("the server listens").reply();
        Some(value.expect("the window is there").value)
    }

    /// Takes the parts of what [`ask`](Self::ask) began, and returns how long they are.
    fn take_parts(&self) -> usize {
        let property = self.atom("TAKEN");
        let mut length = 0;
        loop {
            self.wait("part", |event| match event {
                Event::PropertyNotify(event) => (event.atom == property
                    && event.state == x11rb::protocol::xproto::Property::NEW_VALUE)
                    .then_some(()),
                _ => None,
            });
            let any = AtomEnum::ANY;
            let part = self
                .connection
                .get_property(true, self.window, property, any, 0, 1 << 20);
            let part = part.expect("the server listens").reply();
            let part = part.expect("the window is there").value;
            if part.is_empty() {
                return length;
            }
            length += part.len();
        }
    }

    fn say(&self, to: Window, kind: &str, data: [u32; 5]) {
        let event = ClientMessageEvent::new(32, to, self.atom(kind), data);
        let _ = self
            .connection
            .send_event(false, to, EventMask::NO_EVENT, event);
        self.connection.flush().expect("the server lives");
    }

    /// Waits for a message of this `kind`.
    fn hear(&self, kind: &str) -> [u32; 5] {
        let atom = self.atom(kind);
        self.wait(kind, |event| match event {
            Event::ClientMessage(event) if event.type_ == atom => Some(event.data.as_data32()),
            _ => None,
        })
    }
}

fn copies_go_between_an_x11_app_and_a_wayland_app() -> Result<(), String> {
    // On a busy machine the compositor now and then never shows a window that its X
    // server has.
    for _ in 0..3 {
        let session = Wayland::start("x11-copies", &[])?;
        let on_x11 = session.x11_client(&this("exchanges"))?;
        if exchange_copies(&session, on_x11) {
            return Ok(());
        }
    }
    panic!("the window does not show");
}

/// The same with an X server that is an ordinary client of the compositor. The one that
/// is installed does not always notice that a window opened, and then the check is skipped.
fn copies_go_through_an_x_server_beside_the_compositor() -> Result<(), String> {
    const BRIDGE: &str = "/usr/bin/xwayland-satellite";
    if !Path::new(BRIDGE).exists() {
        return Err(format!("{OPTIONAL}there is no {BRIDGE}"));
    }
    let session = Wayland::start("x11-beside", &[])?;
    let mut bridge = Command::new(BRIDGE);
    bridge.arg(":7");
    let _bridge = session.serve(&bridge, "bridge.log")?;
    let socket = session.temporary().join(".X11-unix/X7");
    wait_for(|| UnixStream::connect(&socket).ok()).ok_or("the X server does not start")?;
    let mut on_x11 = session.x11_client(&this("exchanges"))?;
    on_x11.env("DISPLAY", ":7");
    if !exchange_copies(&session, on_x11) {
        return Err(format!("{OPTIONAL}{BRIDGE} does not show the window"));
    }
    Ok(())
}

/// Copies and selects in a Wayland app and in the X11 app `on_x11` in turn, and pastes
/// both in the other one after each change of the focus. Returns `false` if the window of
/// the X11 app does not show.
fn exchange_copies(session: &Wayland, on_x11: Command) -> bool {
    const ROUNDS: usize = 4;
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    let turn = || {
        session.modifiers([8, 0, 0], 0);
        for (code, pressed) in [(ALT, true), (TAB, true), (TAB, false), (ALT, false)] {
            session.key(code, pressed);
        }
        session.modifiers([0; 3], 0);
    };
    let mut on_wayland = Client::start(session.client(&this("hides-files")));
    let mut waits = Some(on_x11);
    let mut on_x11 = None;
    let mut lost = Vec::new();
    for round in 0..ROUNDS {
        let [copied, selected] = [10 + 2 * round, 11 + 2 * round];
        let [copy, select] = [copied, selected].map(|length| "x".repeat(length));
        says(&mut on_wayland, &format!("copy {copy}"), "copied true");
        says(
            &mut on_wayland,
            &format!("select {select}"),
            "selected true",
        );
        match waits.take() {
            Some(command) => {
                on_x11 = Some(Client::start(command));
                let shows = || session.titles().iter().any(|title| title == EXCHANGES);
                if wait_for(|| shows().then_some(())).is_none() {
                    return false;
                }
            }
            None => turn(),
        }
        let on_x11 = on_x11.as_mut().expect("the first round starts it");
        says(on_x11, "paste", &format!("pasted {copied} true"));
        says(on_x11, "middle", &format!("pasted {selected} true"));

        let [copied, selected] = [copied + 100, selected + 100];
        let [copy, select] = [copied, selected].map(|length| "x".repeat(length));
        says(on_x11, &format!("copy {copied}"), "copied true");
        says(on_x11, &format!("select {selected}"), "copied true");
        // The compositor hears of a copy a little after the app made it, and refuses it
        // when the focus has gone by then. A busy machine gets more time in each round.
        thread::sleep(Duration::from_millis(100 << round));
        turn();
        for (paste, wanted) in [
            ("paste", format!("pasted {copy}")),
            ("middle", format!("middle {select}")),
        ] {
            if let Err(said) = asks(&mut on_wayland, paste, &wanted, Duration::from_secs(2)) {
                lost.push(format!("round {round}: {said:?} instead of {wanted}"));
            }
        }
    }
    assert!(lost.len() < ROUNDS, "{lost:#?}");

    let on_x11 = on_x11.as_mut().expect("the first round starts it");
    says(&mut on_wayland, "image 700", "copied true");
    turn();
    says(on_x11, "picture", "pasted picture 700 true");
    for round in 0..ROUNDS {
        says(on_x11, "image 600", "copied true");
        thread::sleep(Duration::from_millis(100 << round));
        turn();
        let wanted = "pasted picture 600 true";
        match asks(&mut on_wayland, "picture", wanted, Duration::from_secs(5)) {
            Ok(()) => break,
            Err(said) => assert!(round + 1 < ROUNDS, "{said:?} instead of {wanted}"),
        }
        turn();
    }
    true
}

/// Writes `line` to `client` until it answers `wanted`. Returns its last answer if it
/// does not within `patience`.
fn asks(
    client: &mut Client,
    line: &str,
    wanted: &str,
    patience: Duration,
) -> Result<(), Option<String>> {
    let end = Instant::now() + patience;
    let is_answer = |said: &str| {
        let what = said.split(' ').next();
        ["copied", "selected", "pasted", "middle"].contains(&what.unwrap_or_default())
    };
    loop {
        client.say(line);
        let (_, said) = client.until(is_answer);
        if said.as_deref() == Some(wanted) {
            return Ok(());
        }
        if Instant::now() >= end {
            return Err(said);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// The same for an answer that has to come.
fn says(client: &mut Client, line: &str, wanted: &str) {
    if let Err(said) = asks(client, line, wanted, PATIENCE) {
        panic!("{line}: {said:?} instead of {wanted}");
    }
}

/// Returns the window of the only app on `bare`.
fn window_on(bare: &Bare) -> Window {
    wait_for(|| bare.windows().first().copied()).expect("the window shows")
}

/// Lets `client` do `line` until it pastes `length` bytes. A slow machine can take longer
/// than a paste waits, so nothing may come, but never something else.
fn pastes(client: &mut Client, line: &str, length: usize) {
    let done = wait_for(|| {
        client.say(line);
        let (_, came) = client.until(|line| line.starts_with("pasted "));
        let came = came.expect("the client answers");
        if came == "pasted nothing" {
            return None;
        }
        assert_eq!(came, format!("pasted {length} true"));
        Some(())
    });
    assert!(done.is_some(), "{line} never brings {length} bytes");
}

fn text_of_any_length_goes_between_x11_apps() -> Result<(), String> {
    let bare = Bare::start("copies-x11")?;
    let start = || {
        let client = Client::start(bare.command("exchanges"));
        skip_to(&client, "ready");
        client
    };
    let (mut own, mut twin) = (start(), start());
    let exchange = |from: &mut Client, to: &mut Client, length: usize| {
        from.say(&format!("copy {length}"));
        skip_to(from, "copied true");
        for paste in ["paste", "wait"] {
            pastes(to, paste, length);
        }
    };
    for length in [1, 40_000, LONG] {
        exchange(&mut own, &mut twin, length);
        exchange(&mut twin, &mut own, length);
    }
    own.say("copy 7");
    skip_to(&own, "copied true");
    own.say("paste");
    skip_to(&own, "pasted 7 true");
    own.say("select 9");
    skip_to(&own, "copied true");
    twin.say("middle");
    skip_to(&twin, "pasted 9 true");
    twin.say("paste");
    skip_to(&twin, "pasted 7 true");
    own.say("hide");
    twin.say("wait");
    skip_to(&twin, "pasted 7 true");

    let other = Other::new(&bare);
    let list = |selection| {
        let list = other.ask(selection, other.atom("TARGETS"));
        let list = list.expect("the app lists its types");
        let (words, _) = list.as_chunks::<4>();
        let each = words.iter().map(|word| u32::from_ne_bytes(*word));
        each.collect::<Vec<_>>()
    };
    let secret = other.atom("x-kde-passwordManagerHint");
    assert!(!list("CLIPBOARD").contains(&secret));
    own.say("secret");
    skip_to(&own, "copied true");
    assert!(list("CLIPBOARD").contains(&secret));
    assert_eq!(
        other.ask("CLIPBOARD", secret).as_deref(),
        Some(&b"secret"[..])
    );
    assert_eq!(other.ask("CLIPBOARD", other.atom("image/png")), None);
    own.say(&format!("copy {LONG}"));
    skip_to(&own, "copied true");
    let text = other.atom("UTF8_STRING");
    for _ in 0..2 {
        let length = other.ask("CLIPBOARD", text).expect("the app has a text");
        assert_eq!(length, (LONG as u32).to_ne_bytes());
    }
    assert_eq!(
        other.take_parts(),
        LONG,
        "a transfer mixes with an older one"
    );
    for client in [own, twin] {
        assert!(client.finish(), "a client ended with an error");
    }
    Ok(())
}

fn images_go_between_x11_apps_and_other_programs() -> Result<(), String> {
    let bare = Bare::start("images-x11")?;
    let start = || {
        let client = Client::start(bare.command("exchanges"));
        skip_to(&client, "ready");
        client
    };
    let (mut own, mut twin) = (start(), start());
    own.say("image 700");
    skip_to(&own, "copied true");
    for client in [&mut own, &mut twin] {
        client.say("picture");
        skip_to(client, "pasted picture 700 true");
    }
    twin.say("paste");
    skip_to(&twin, "pasted 7 false");

    // Another program asks for the image before it is encoded, and for the text meanwhile.
    let other = Other::new(&bare);
    let (png, text, taken) = (
        other.atom("image/png"),
        other.atom("UTF8_STRING"),
        other.atom("TAKEN"),
    );
    let bytes = crate::data::encoded(200);
    own.say("slow 200");
    skip_to(&own, "copied true");
    let list = other.ask("CLIPBOARD", other.atom("TARGETS"));
    let list = list.expect("the app lists its types");
    let first = list.as_chunks::<4>().0.get(2);
    assert_eq!(first.map(|kind| u32::from_ne_bytes(*kind)), Some(png));
    let (selection, time) = (other.atom("CLIPBOARD"), x11rb::CURRENT_TIME);
    let asked = bare
        .connection
        .convert_selection(other.window, selection, png, taken, time);
    asked.expect("the server listens");
    assert_eq!(
        other.ask_into("BESIDE", "CLIPBOARD", text).as_deref(),
        Some(&b"caption"[..])
    );
    other.wait("image", |event| match event {
        Event::SelectionNotify(event) => {
            (event.target == png && event.property == taken).then_some(())
        }
        _ => None,
    });
    assert_eq!(other.ask("CLIPBOARD", png), Some(bytes.clone()));

    // A copy that goes before it is encoded is refused.
    own.say("slow 200");
    skip_to(&own, "copied true");
    let asked = bare
        .connection
        .convert_selection(other.window, selection, png, taken, time);
    asked.expect("the server listens");
    bare.connection.flush().expect("the server lives");
    own.say("copy 3");
    skip_to(&own, "copied true");
    assert_eq!(other.ask("CLIPBOARD", png), None);

    // Another program has an image, of which half comes before it stops.
    other.own("CLIPBOARD");
    for is_whole in [true, false] {
        own.say("picture");
        let asked = other.asked();
        let kind = AtomEnum::ATOM.into();
        other.put_atoms(asked.requestor, asked.property, kind, &[text, png]);
        other.answer(&asked, true);
        let asked = other.asked();
        assert_eq!(asked.target, png);
        if is_whole {
            other.put(asked.requestor, asked.property, png, &bytes);
        } else {
            let length = [bytes.len() as u32];
            other.put_atoms(asked.requestor, asked.property, other.atom("INCR"), &length);
        }
        other.answer(&asked, true);
        if is_whole {
            skip_to(&own, "pasted picture 200 true");
        } else {
            own.say("select 5");
            skip_to(&own, "copied true");
            skip_to(&own, "pasted no picture");
        }
    }
    for client in [own, twin] {
        assert!(client.finish(), "a client ended with an error");
    }
    Ok(())
}

/// The images would come for ever, a byte at a time.
fn a_slow_image_gives_way_to_a_newer_paste_on_x11() -> Result<(), String> {
    let bare = Bare::start("slow-image-x11")?;
    let mut client = Client::start(bare.command("exchanges"));
    skip_to(&client, "ready");
    let other = Other::new(&bare);
    let (png, text) = (other.atom("image/png"), other.atom("UTF8_STRING"));
    let (list, incr) = (other.atom("TARGETS"), other.atom("INCR"));
    other.own("CLIPBOARD");
    let tell_types = || {
        let asked = other.asked();
        assert_eq!(asked.target, list);
        let kind = AtomEnum::ATOM.into();
        other.put_atoms(asked.requestor, asked.property, kind, &[text, png]);
        other.answer(&asked, true);
    };

    client.say("picture");
    tell_types();
    let image = other.asked();
    assert_eq!(image.target, png);
    let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
    let _ = bare
        .connection
        .change_window_attributes(image.requestor, &hears);
    other.put_atoms(image.requestor, image.property, incr, &[1 << 20]);
    other.answer(&image, true);

    let since = Instant::now();
    client.say("paste");
    let asked = loop {
        let next = other.wait("part or question", |event| match event {
            Event::PropertyNotify(event) => {
                (event.atom == image.property && event.state == Property::DELETE).then_some(None)
            }
            Event::SelectionRequest(event) => Some(Some(event)),
            _ => None,
        });
        if let Some(asked) = next {
            break asked;
        }
        thread::sleep(Duration::from_millis(50));
        other.put(image.requestor, image.property, png, b"x");
    };
    let waited = since.elapsed();
    assert!(waited < Duration::from_secs(15), "{waited:?}");
    assert_eq!(asked.target, list);
    let kind = AtomEnum::ATOM.into();
    other.put_atoms(asked.requestor, asked.property, kind, &[text]);
    other.answer(&asked, true);
    let asked = other.asked();
    assert_eq!(asked.target, text);
    other.put(asked.requestor, asked.property, text, b"xxxxx");
    other.answer(&asked, true);
    skip_to(&client, "pasted no picture");
    skip_to(&client, "pasted 5 true");

    // The newest of two images has all the time.
    client.say("picture");
    client.say("picture");
    tell_types();
    other.asked();
    tell_types();
    let asked = other.asked();
    thread::sleep(Duration::from_secs(1));
    let bytes = crate::data::encoded(20);
    other.put(asked.requestor, asked.property, png, &bytes);
    other.answer(&asked, true);
    skip_to(&client, "pasted no picture");
    skip_to(&client, "pasted picture 20 true");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_app_that_ends_still_gives_all_of_its_image() -> Result<(), String> {
    let bare = Bare::start("image-ends-x11")?;
    let mut own = Client::start(bare.command("exchanges"));
    skip_to(&own, "ready");
    own.say("slow 400");
    skip_to(&own, "copied true");
    let other = Other::new(&bare);
    let (png, incr) = (other.atom("image/png"), other.atom("INCR"));
    let (selection, taken) = (other.atom("CLIPBOARD"), other.atom("TAKEN"));
    let time = x11rb::CURRENT_TIME;
    let asked = bare
        .connection
        .convert_selection(other.window, selection, png, taken, time);
    asked.expect("the server listens");
    let text = other.atom("UTF8_STRING");
    let text = other.ask_into("BESIDE", "CLIPBOARD", text);
    assert!(text.is_some(), "the app heard of both");
    let ends = thread::spawn(move || own.finish());
    other.wait("image", |event| match event {
        Event::SelectionNotify(event) => (event.target == png).then_some(()),
        _ => None,
    });
    let any = AtomEnum::ANY;
    let first = bare
        .connection
        .get_property(true, other.window, taken, any, 0, 1);
    let first = first.expect("the server listens").reply();
    assert_eq!(first.expect("the window is there").type_, incr);
    assert_eq!(other.take_parts(), crate::data::encoded(400).len());
    assert!(
        ends.join().expect("it ends"),
        "the client ended with an error"
    );
    Ok(())
}

fn an_x11_app_outlives_a_paste_from_a_broken_program() -> Result<(), String> {
    let bare = Bare::start("broken-paste-x11")?;
    let mut client = Client::start(bare.command("exchanges"));
    skip_to(&client, "ready");
    let other = Other::new(&bare);
    let text = other.atom("UTF8_STRING");
    let (list, incr) = (other.atom("TARGETS"), other.atom("INCR"));
    let atoms = AtomEnum::ATOM.into();
    other.own("CLIPBOARD");

    for paste in ["paste", "wait"] {
        client.say(paste);
        other.asked();
        skip_to(&client, "pasted nothing");
    }

    // An old program has no list of its types.
    client.say("paste");
    let asked = other.asked();
    assert_eq!(asked.target, list);
    other.answer(&asked, false);
    let asked = other.asked();
    assert_eq!(asked.target, text);
    other.put(asked.requestor, asked.property, text, b"xxxxx");
    other.answer(&asked, true);
    skip_to(&client, "pasted 5 true");

    // One that lists pictures alone has no text.
    client.say("paste");
    let asked = other.asked();
    other.put_atoms(
        asked.requestor,
        asked.property,
        atoms,
        &[other.atom("image/png")],
    );
    other.answer(&asked, true);
    skip_to(&client, "pasted nothing");

    // The parts never end.
    client.say("paste");
    let asked = other.asked();
    other.put_atoms(asked.requestor, asked.property, atoms, &[text, list, 7, 0]);
    other.answer(&asked, true);
    let asked = other.asked();
    let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
    let _ = bare
        .connection
        .change_window_attributes(asked.requestor, &hears);
    other.put_atoms(asked.requestor, asked.property, incr, &[u32::MAX]);
    other.answer(&asked, true);
    let part = vec![b'x'; 8 << 20];
    let mut sent = 0;
    loop {
        let until = Instant::now() + Duration::from_millis(700);
        let taken = loop {
            bare.connection.flush().expect("the server lives");
            match bare.connection.poll_for_event().expect("the server lives") {
                Some(Event::PropertyNotify(event))
                    if event.atom == asked.property && event.state == Property::DELETE =>
                {
                    break true;
                }
                Some(_) => {}
                None if Instant::now() > until => break false,
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        if !taken || sent > 12 {
            break;
        }
        other.put(asked.requestor, asked.property, text, &part);
        sent += 1;
    }
    skip_to(&client, "pasted nothing");
    assert!((1..=10).contains(&sent), "it took {sent} parts of 8 MiB");

    // A program that asks for a long text and never takes it holds nothing up.
    client.say(&format!("copy {LONG}"));
    skip_to(&client, "copied true");
    assert_eq!(
        other.ask("CLIPBOARD", text),
        Some((LONG as u32).to_ne_bytes().into())
    );
    client.say("paste");
    skip_to(&client, &format!("pasted {LONG} true"));
    let kind = other.atom("ATOM_PAIR");
    let many: Vec<Atom> = (0..10_000).collect();
    other.put_atoms(other.window, other.atom("TAKEN"), kind, &many);
    assert!(other.ask("CLIPBOARD", other.atom("MULTIPLE")).is_some());
    client.say("copy 3");
    skip_to(&client, "copied true");
    assert_eq!(other.ask("CLIPBOARD", text).as_deref(), Some(&b"xxx"[..]));
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_app_gives_what_it_copied_away_as_it_ends() -> Result<(), String> {
    let bare = Bare::start("saves-x11")?;
    let other = Other::new(&bare);
    other.own("CLIPBOARD_MANAGER");
    let mut client = Client::start(bare.command("exchanges"));
    skip_to(&client, "ready");
    client.say("copy 6");
    skip_to(&client, "copied true");
    client.say("");
    let asked = other.asked();
    assert_eq!(asked.target, other.atom("SAVE_TARGETS"));
    let (one, two, text) = (
        other.atom("ONE"),
        other.atom("TWO"),
        other.atom("UTF8_STRING"),
    );
    let pairs = [text, one, other.atom("image/png"), two];
    let taken = other.atom("TAKEN");
    other.put_atoms(other.window, taken, other.atom("ATOM_PAIR"), &pairs);
    let left = other.ask("CLIPBOARD", other.atom("MULTIPLE"));
    let left = left.expect("the app gives several types");
    let (words, _) = left.as_chunks::<4>();
    let left: Vec<_> = words.iter().map(|word| u32::from_ne_bytes(*word)).collect();
    assert_eq!(left, [text, one, pairs[2], x11rb::NONE]);
    let any = AtomEnum::ANY;
    let value = bare
        .connection
        .get_property(false, other.window, one, any, 0, 64);
    let value = value.expect("the server listens").reply();
    assert_eq!(value.expect("the window is there").value, b"xxxxxx");
    other.answer(&asked, true);
    let ended = wait_for(|| client.has_ended().then_some(()));
    assert!(ended.is_some(), "the client stays");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn files_of_another_program_fall_on_an_x11_window() -> Result<(), String> {
    let bare = Bare::start("drops-x11")?;
    let mut client = Client::start(bare.command("exchanges"));
    skip_to(&client, "ready");
    let window = window_on(&bare);
    let other = Other::new(&bare);
    let aware = other.numbers(window, other.atom("XdndAware"));
    assert_eq!(aware, [5]);
    let (list, copy) = (other.atom("text/uri-list"), other.atom("XdndActionCopy"));
    let own = other.window;
    let place = |x: u32, y: u32| [own, 0, x << 16 | y, 1, copy];
    let give = |paths: &[u8]| {
        let asked = other.asked();
        assert_eq!(asked.target, list);
        other.put(asked.requestor, asked.property, list, paths);
        other.answer(&asked, true);
    };
    other.own("XdndSelection");

    // The app reads the files while they hover.
    other.say(window, "XdndEnter", [own, 5 << 24, 0, list, 0]);
    other.say(window, "XdndPosition", place(30, 40));
    assert_eq!(other.hear("XdndStatus"), [window, 3, 0, 0, copy]);
    give(b"file:///a%20b\r\nfile:///c\r\n");
    skip_to(&client, "over /a b /c");
    other.say(window, "XdndPosition", place(35, 45));
    other.hear("XdndStatus");
    other.say(window, "XdndDrop", [own, 0, 1, 0, 0]);
    skip_to(&client, "fell /a b /c at 35 45");
    assert_eq!(other.hear("XdndFinished")[..3], [window, 1, copy]);

    // The types are in a list, and the files leave.
    let names = [other.atom("a"), other.atom("b"), other.atom("c"), list];
    let types = other.atom("XdndTypeList");
    other.put_atoms(own, types, AtomEnum::ATOM.into(), &names);
    other.say(
        window,
        "XdndEnter",
        [own, 4 << 24 | 1, names[0], names[1], names[2]],
    );
    other.say(window, "XdndPosition", place(30, 40));
    other.hear("XdndStatus");
    give(b"file:///d\r\n");
    skip_to(&client, "over /d");
    other.say(window, "XdndLeave", [own, 0, 0, 0, 0]);
    skip_to(&client, "gone");

    // A drag without files is not for the app.
    other.say(window, "XdndEnter", [own, 5 << 24, names[0], 0, 0]);
    other.say(window, "XdndPosition", place(30, 40));
    assert_eq!(other.hear("XdndStatus")[1] & 1, 0);
    other.say(window, "XdndDrop", [own, 0, 1, 0, 0]);
    assert_eq!(other.hear("XdndFinished")[1], 0);

    // The files never come.
    other.say(window, "XdndEnter", [own, 5 << 24, list, 0, 0]);
    other.say(window, "XdndPosition", place(30, 40));
    other.hear("XdndStatus");
    other.asked();
    other.say(window, "XdndDrop", [own, 0, 1, 0, 0]);
    skip_to(&client, "gone");
    assert_eq!(other.hear("XdndFinished")[1], 0);

    // Messages without sense and order do nothing.
    for kind in [
        "XdndPosition",
        "XdndDrop",
        "XdndLeave",
        "XdndStatus",
        "XdndFinished",
    ] {
        other.say(window, kind, [u32::MAX; 5]);
        other.say(window, kind, [own, 0, 0, 0, 0]);
    }
    other.say(window, "XdndEnter", [u32::MAX, u32::MAX, u32::MAX, 0, 0]);
    other.say(window, "XdndEnter", [own, 1 << 24, list, 0, 0]);
    other.say(window, "XdndPosition", place(1, 1));

    // The other program ends while its files are over the app.
    let source = Other::new(&bare);
    source.say(window, "XdndEnter", [source.window, 5 << 24, list, 0, 0]);
    source.say(
        window,
        "XdndPosition",
        [source.window, 0, 30 << 16 | 40, 1, copy],
    );
    source.hear("XdndStatus");
    give(b"file:///e\r\n");
    skip_to(&client, "over /e");
    bare.connection
        .destroy_window(source.window)
        .expect("the server listens")
        .check()
        .expect("the window is there");
    skip_to(&client, "gone");
    client.say("copy 1");
    skip_to(&client, "copied true");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn text_of_another_program_falls_on_an_x11_window() -> Result<(), String> {
    let bare = Bare::start("text-drops-x11")?;
    let client = Client::start(bare.command(TAKES_TEXT));
    skip_to(&client, "ready");
    let window = window_on(&bare);
    let other = Other::new(&bare);
    let own = other.window;
    other.own("XdndSelection");
    let copy = other.atom("XdndActionCopy");
    let [list, text, incr] = ["text/uri-list", "text/plain", "INCR"].map(|name| other.atom(name));
    let enter = |list: Atom| {
        other.say(window, "XdndEnter", [own, 5 << 24, text, list, 0]);
        other.say(window, "XdndPosition", [own, 0, 30 << 16 | 40, 1, copy]);
        assert_eq!(other.hear("XdndStatus"), [window, 3, 0, 0, copy]);
    };
    let give = |kind: Atom, bytes: &[u8]| {
        let asked = other.asked();
        assert_eq!(asked.target, kind);
        other.put(asked.requestor, asked.property, kind, bytes);
        other.answer(&asked, true);
    };
    let falls = || other.say(window, "XdndDrop", [own, 0, 1, 0, 0]);
    let ends = |how: u32| assert_eq!(other.hear("XdndFinished")[1], how);

    enter(0);
    skip_to(&client, "window is under a text true");
    falls();
    give(text, b"some words");
    skip_to(&client, "window is under a text false");
    skip_to(&client, "window takes 10 \"some words\" [] at 30 40");
    ends(1);

    enter(list);
    give(list, b"https://example.org/\r\n");
    skip_to(&client, "window is under a text true");
    falls();
    let link = "\"https://example.org/\"";
    skip_to(
        &client,
        &format!("window takes 20 {link} [{link}] at 30 40"),
    );
    ends(1);

    enter(list);
    give(list, b"https://example.org/\r\nfile:///a\r\n");
    skip_to(&client, "over /a");
    falls();
    skip_to(&client, "fell /a at 30 40");
    ends(1);

    // The list names nothing, so the text counts.
    enter(list);
    give(list, b"nothing\r\n");
    skip_to(&client, "window is under a text true");
    falls();
    give(text, b"words");
    skip_to(&client, "window takes 5 \"words\" [] at 30 40");
    ends(1);

    // The source stops halfway.
    enter(0);
    falls();
    let asked = other.asked();
    other.put_atoms(asked.requestor, asked.property, incr, &[LONG as u32]);
    other.answer(&asked, true);
    skip_to(&client, "window is under a text false");
    ends(0);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

/// Presses at `from` and moves to `to` as a hand does.
fn pull(bare: &Bare, from: (i16, i16), to: (i16, i16)) {
    bare.point(from.0, from.1);
    bare.fake(BUTTON_PRESS_EVENT, 1, (0, 0));
    for step in 1..=10 {
        let along = |from: i16, to: i16| from + (to - from) * step / 10;
        bare.point(along(from.0, to.0), along(from.1, to.1));
    }
}

fn a_drag_of_an_x11_app_reaches_its_windows_and_another_program() -> Result<(), String> {
    let bare = Bare::start("drags-x11")?;
    let mut takes = Client::start(bare.command("exchanges"));
    skip_to(&takes, "ready");
    let taker = window_on(&bare);
    let moves = |window: Window, x: i32, y: i32| {
        let place = ConfigureWindowAux::new().x(x).y(y);
        let moved = bare.connection.configure_window(window, &place);
        moved
            .expect("the server listens")
            .check()
            .expect("the window is there");
    };
    moves(taker, 500, 20);
    let mut command = bare.command("drags");
    command.env(CONTENT, "files");
    let client = Client::start(command);
    let two = wait_for(|| {
        let windows = bare.windows();
        (windows.len() == 3).then_some(windows)
    });
    let two = two.expect("both windows show");
    let own: Vec<_> = two.into_iter().filter(|one| *one != taker).collect();
    let red = |window: Window| {
        let kind = x11rb::protocol::xproto::ImageFormat::Z_PIXMAP;
        let image = bare.connection.get_image(kind, window, 20, 20, 1, 1, !0);
        let image = image.ok().and_then(|image| image.reply().ok());
        image.is_some_and(|image| image.data[..3] == [0, 0, 255])
    };
    moves(own[0], 10, 10);
    moves(own[1], 250, 10);
    let first = wait_for(|| own.iter().copied().find(|window| red(*window)));
    let first = first.expect("the source shows");
    let second = own.into_iter().find(|window| *window != first);
    moves(first, 10, 10);
    moves(second.expect("there are two"), 250, 10);
    let release = || bare.fake(BUTTON_RELEASE_EVENT, 1, (0, 0));
    let begin = (30, 30);

    pull(&bare, begin, (60, 100));
    skip_to(&client, "begins");
    release();
    skip_to(&client, "first gets 7 at 50 50");
    skip_to(&client, "end true");

    pull(&bare, begin, (300, 60));
    skip_to(&client, "begins");
    release();
    skip_to(&client, "second gets 7 at 50 50");
    skip_to(&client, "end true");

    pull(&bare, begin, (540, 70));
    skip_to(&takes, "over /a b");
    release();
    skip_to(&takes, "fell /a b at 40 50");
    skip_to(&client, "did Copy");
    skip_to(&client, "end true");

    pull(&bare, begin, (540, 70));
    skip_to(&takes, "over /a b");
    bare.point(400, 500);
    skip_to(&takes, "gone");
    release();
    skip_to(&client, "end false");

    pull(&bare, begin, (540, 70));
    skip_to(&takes, "over /a b");
    bare.focus(first);
    bare.key(1);
    skip_to(&takes, "gone");
    skip_to(&client, "end false");
    release();

    // A program that takes the drag and then never says that it is done, and one that
    // says nothing at all.
    let other = Other::new(&bare);
    let aware = other.atom("XdndAware");
    other.put_atoms(other.window, aware, AtomEnum::ATOM.into(), &[5]);
    bare.connection
        .map_window(other.window)
        .expect("the server listens");
    bare.connection.flush().expect("the server lives");
    pull(&bare, begin, (550, 350));
    let source = other.hear("XdndEnter")[0];
    other.hear("XdndPosition");
    release();
    other.hear("XdndLeave");
    skip_to(&client, "end false");

    let moves = other.atom("XdndActionMove");
    let accept = || {
        let end = 550 << 16 | 350;
        while other.hear("XdndPosition")[2] != end {
            other.say(source, "XdndStatus", [other.window, 1, 0, 0, moves]);
        }
        other.say(source, "XdndStatus", [other.window, 1, 0, 0, moves]);
    };
    pull(&bare, begin, (550, 350));
    accept();
    release();
    other.hear("XdndDrop");
    let list = other.atom("text/uri-list");
    let files = other.ask("XdndSelection", list);
    assert_eq!(files.as_deref(), Some(&b"file:///a%20b\r\n"[..]));
    other.say(source, "XdndFinished", [other.window, 1, moves, 0, 0]);
    skip_to(&client, "did Move");
    skip_to(&client, "end true");

    pull(&bare, begin, (550, 350));
    accept();
    release();
    other.hear("XdndDrop");
    bare.connection
        .destroy_window(other.window)
        .expect("the server listens")
        .check()
        .expect("the window is there");
    skip_to(&client, "end false");
    assert!(client.finish(), "the source ended with an error");
    takes.say("");
    assert!(takes.finish(), "the taker ended with an error");
    Ok(())
}

fn every_kind_of_content_goes_from_an_x11_app_to_another_program() -> Result<(), String> {
    let bare = Bare::start("contents-x11")?;
    let other = Other::new(&bare);
    let aware = other.atom("XdndAware");
    other.put_atoms(other.window, aware, AtomEnum::ATOM.into(), &[5]);
    bare.connection
        .map_window(other.window)
        .expect("the server listens");
    bare.connection.flush().expect("the server lives");
    let cases: [(&str, &str, &[u8], &str); 4] = [
        ("text", "UTF8_STRING", b"seven \xc2\xa77", "Copy"),
        (
            "links",
            "text/uri-list",
            b"https://example.org/\r\n",
            "Copy",
        ),
        ("bytes", "application/x-smudge-check", &[0, 255, 1], "Move"),
        ("link", "UTF8_STRING", b"seven \xc2\xa77", "Link"),
    ];
    for (content, kind, wanted, action) in cases {
        let mut command = bare.command("drags-alone");
        command.env(CONTENT, content);
        let client = Client::start(command);
        let window = wait_for(|| {
            let mut windows = bare.windows().into_iter();
            windows.find(|one| *one != other.window)
        });
        let window = window.expect("the source shows");
        let place = bare
            .connection
            .translate_coordinates(window, bare.root, 0, 0);
        let place = place.expect("the server listens").reply();
        let place = place.expect("the window is there");
        let action = (action, other.atom(&format!("XdndAction{action}")));
        for takes in [false, true] {
            pull(&bare, (place.dst_x + 20, place.dst_y + 20), (550, 350));
            skip_to(&client, "begins");
            let source = other.hear("XdndEnter")[0];
            let accepted = u32::from(takes);
            loop {
                let asked = other.hear("XdndPosition");
                assert!(action.0 != "Link" || asked[4] == action.1);
                if asked[2] == 550 << 16 | 350 {
                    break;
                }
                other.say(
                    source,
                    "XdndStatus",
                    [other.window, accepted, 0, 0, action.1],
                );
            }
            other.say(
                source,
                "XdndStatus",
                [other.window, accepted, 0, 0, action.1],
            );
            bare.fake(BUTTON_RELEASE_EVENT, 1, (0, 0));
            if !takes {
                other.hear("XdndLeave");
                let (before, last) = client.until(|line| line == "end false");
                assert!(last.is_some(), "{content}: {before:?}");
                assert!(!before.iter().any(|line| line.starts_with("did")));
                continue;
            }
            other.hear("XdndDrop");
            let target = other.atom(kind);
            let came = other.ask("XdndSelection", target);
            assert_eq!(came.as_deref(), Some(wanted), "{content}");
            other.say(source, "XdndFinished", [other.window, 1, action.1, 0, 0]);
            skip_to(&client, &format!("did {}", action.0));
            skip_to(&client, "end true");
        }
        assert!(client.finish(), "{content}: the source ended with an error");
    }
    Ok(())
}

/// Says how long `text` is, and whether it is the one that such a client copies.
fn pasted(text: Option<String>) {
    match text {
        Some(text) => println!(
            "pasted {} {}",
            text.len(),
            text.bytes().all(|one| one == b'x')
        ),
        None => println!("pasted nothing"),
    }
}

/// Copies and pastes as the lines of the check say, and tells of the files over it, and
/// of the text if it `takes_text`.
fn exchanges(takes_text: bool) -> ExitCode {
    let build = move || {
        println!("ready");
        let names = |files: &[smudge_core::dropped_file::DroppedFile]| {
            let each = files.iter().filter_map(|file| file.path());
            let each = each.map(|path| path.display().to_string());
            each.collect::<Vec<_>>().join(" ")
        };
        let zone = panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(Color::WHITE)
            .on_file_hover(move |files| match files {
                Some([]) => {}
                Some(files) => println!("over {}", names(files)),
                None => println!("gone"),
            })
            .on_file_drop(move |files, at| println!("fell {} at {} {}", names(files), at.x, at.y));
        if takes_text {
            crate::data::takes_text(zone, "window")
        } else {
            zone
        }
    };
    let attributes = WindowAttributes::new()
        .title(EXCHANGES)
        .size(Size::new(200.0, 100.0));
    exit(run_with(attributes, build, |_| {
        listen_for(|line| {
            if crate::data::pictures(line) {
                return true;
            }
            let words: Vec<&str> = line.split(' ').collect();
            let text = |length: &str| "x".repeat(length.parse().expect("a length"));
            let copied = |done: Option<bool>| println!("copied {}", done == Some(true));
            match *words {
                ["copy", length] => copied(clipboard::with(|own| own.try_set(text(length)))),
                ["select", length] => copied(clipboard::with(|own| {
                    let own = own.selection().expect("the server has a selection");
                    own.try_set(text(length))
                })),
                ["secret"] => copied(clipboard::with(|own| own.try_set_sensitive(text("4")))),
                ["paste"] => clipboard::read(pasted),
                ["middle"] => clipboard::read_selection(pasted),
                ["wait"] => pasted(clipboard::with(|own| own.get()).flatten()),
                ["hide"] => smudge_core::window::set_visible(false),
                _ => return false,
            }
            true
        });
    }))
}

/// Runs the client `name`, if it is one of these.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    match name {
        EXCHANGES => Some(exchanges(false)),
        TAKES_TEXT => Some(exchanges(true)),
        _ => None,
    }
}
