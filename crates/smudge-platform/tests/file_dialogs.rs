//! File dialogs of an app on a desktop whose portal is a stand-in, from the request to
//! the answer. A static program passes this too.

#![cfg(all(feature = "_window", target_os = "linux"))]

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use rustix::net::{RecvFlags, recv};
use smudge_core::element::{Element, show};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::pct;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Capability, PopupPlace, SurfaceRole, SurfaceState, WindowAttributes, WindowHandle,
};
use smudge_platform::files::{DialogError, DialogResult, FileDialog, dialogs_supported};
use smudge_test::Harness;

#[path = "../src/bus_tests/fake.rs"]
#[allow(dead_code, reason = "the tests of the bus use the rest")]
mod fake;

use fake::{Fake, Field, message, put_signature, put_str, put_u32};

/// The directory of a check that runs in a process of its own.
const PLACE: &str = "SMUDGE_TEST_PLACE";

const PATIENCE: Duration = Duration::from_secs(20);

/// A point on every button.
const AT: Point = Point { x: 5.0, y: 5.0 };

/// The connection of the portal.
const PORTAL: &str = ":1.7";

/// The object of every dialog, of which only one is open at a time.
const SHOWN: &str = "/shown/1";

type Heard = Rc<RefCell<Vec<DialogResult<PathBuf>>>>;

/// Runs `check`, the body of the test `name`, in a process whose session bus can only be
/// at the socket that `check` gets.
///
/// The path of a socket has a limit of 107 bytes, so the directory has a number and not
/// the name of the test.
fn apart(name: &str, check: impl FnOnce(&Path)) {
    if let Some(place) = env::var_os(PLACE) {
        return check(&Path::new(&place).join("bus"));
    }
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let place = env::temp_dir().join(format!("dialogs-{}-{number}", std::process::id()));
    fs::create_dir_all(&place).expect("the directory is writable");
    let output = Command::new(env::current_exe().expect("this program has a file"))
        .args(["--exact", name, "--nocapture"])
        .env_clear()
        .env(PLACE, &place)
        .env("HOME", &place)
        .env("XDG_RUNTIME_DIR", &place)
        .env("DBUS_SESSION_BUS_ADDRESS", address(&place.join("bus")))
        .output()
        .expect("the test runs again");
    fs::remove_dir_all(&place).expect("the directory is ours");
    let said = String::from_utf8_lossy(&output.stdout);
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}{failed}"
    );
}

fn address(socket: &Path) -> String {
    format!("unix:path={}", socket.display())
}

/// A desktop with a message bus and a portal.
struct Desktop {
    /// The names of the calls that it got.
    calls: Receiver<String>,
    /// Takes what the person chooses in each dialog, or nothing for one that stays open.
    person: Sender<Option<&'static str>>,
}

/// Starts a desktop whose bus is at `socket`.
fn desktop(socket: &Path) -> Desktop {
    let listener = UnixListener::bind(socket).expect("the directory is writable");
    let (tell, calls) = channel();
    let (person, acts) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut bus = Fake(stream.expect("the app connects"));
            assert!(bus.line().starts_with("\0AUTH EXTERNAL "));
            bus.write(b"OK 1234567890abcdef\r\n");
            assert_eq!(bus.line(), "BEGIN\r\n");
            let hello = bus.call();
            bus.answer(hello.serial, "s", &text(":1.42"), false);
            serve(&mut bus, &acts, &tell);
        }
    });
    Desktop { calls, person }
}

impl Desktop {
    /// Waits until the call `member` comes.
    fn expect(&self, member: &str) {
        while self.calls.recv_timeout(PATIENCE).expect(member) != member {}
    }
}

fn text(text: &str) -> Vec<u8> {
    let mut body = Vec::new();
    put_str(&mut body, text, false);
    body
}

/// Serves the app until it leaves the bus.
fn serve(bus: &mut Fake, acts: &Receiver<Option<&str>>, tell: &Sender<String>) {
    while recv(&bus.0, &mut [0], RecvFlags::PEEK).is_ok_and(|(count, _)| count > 0) {
        let call = bus.call();
        match &*call.member {
            "AddMatch" => bus.answer(call.serial, "", &[], false),
            "GetNameOwner" => bus.answer(call.serial, "s", &text(PORTAL), false),
            "OpenFile" | "SaveFile" => {
                let fields = [
                    (5, Field::Number(call.serial)),
                    (7, Field::Str(PORTAL)),
                    (8, Field::Signature("o")),
                ];
                bus.write(&message(2, 9, &fields, &text(SHOWN), false));
            }
            _ => {}
        }
        let _ = tell.send(call.member);
        if call.interface.ends_with("FileChooser")
            && let Ok(Some(uri)) = acts.recv_timeout(PATIENCE)
        {
            choose(bus, uri);
        }
    }
}

fn choose(bus: &mut Fake, uri: &str) {
    let mut body = Vec::new();
    put_u32(&mut body, 0, false);
    put_u32(&mut body, 0, false);
    put_str(&mut body, "uris", false);
    put_signature(&mut body, "as");
    let list = text(uri);
    put_u32(&mut body, list.len() as u32, false);
    body.extend(list);
    let length = (body.len() - 8) as u32;
    body[4..8].copy_from_slice(&length.to_le_bytes());
    let fields = [
        (1, Field::Path(SHOWN)),
        (2, Field::Str("org.freedesktop.portal.Request")),
        (3, Field::Str("Response")),
        (6, Field::Str(":1.42")),
        (7, Field::Str(PORTAL)),
        (8, Field::Signature("ua{sv}")),
    ];
    bus.write(&message(4, 5, &fields, &body, false));
}

/// A button over its whole window that asks for a file.
fn asks(heard: &Heard) -> Element<Panel> {
    let heard = Rc::clone(heard);
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .on_press(move || {
            let ear = Rc::clone(&heard);
            FileDialog::new()
                .title("Open")
                .pick_file(move |answer| ear.borrow_mut().push(answer));
            assert!(heard.borrow().is_empty(), "the handler is over first");
        })
}

/// Turns the app over with `turn` until it heard an answer, which has to be the only one.
fn answer(heard: &Heard, mut turn: impl FnMut()) -> DialogResult<PathBuf> {
    let end = Instant::now() + PATIENCE;
    while heard.borrow().is_empty() {
        assert!(Instant::now() < end, "an answer comes");
        thread::sleep(Duration::from_millis(2));
        turn();
    }
    let mut all = heard.take();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

fn small() -> WindowAttributes {
    WindowAttributes::new().size(Size::new(20.0, 20.0))
}

/// Opens a window of `app` whose button opens a popup that asks for a file.
fn menu(app: &mut Harness, heard: &Heard) -> (WindowHandle, Rc<RefCell<Option<WindowHandle>>>) {
    let popup = Rc::new(RefCell::new(None));
    let (opened, heard) = (Rc::clone(&popup), Rc::clone(heard));
    let window = app.app().open_surface(small(), move || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .on_press(move || {
                let place = PopupPlace::new(Rect::new(0.0, 0.0, 5.0, 5.0));
                let attributes = small().role(SurfaceRole::Popup(place));
                let heard = Rc::clone(&heard);
                *opened.borrow_mut() = Some(window::open(attributes, move || asks(&heard)));
            })
    });
    (window, popup)
}

/// Opens the popup of `window`, presses its button and closes it again.
fn choose_from_menu(
    app: &mut Harness,
    window: &WindowHandle,
    popup: &RefCell<Option<WindowHandle>>,
) {
    press(app, window);
    app.app().take_window_changes();
    let popup = popup.take().expect("the popup opened");
    press(app, &popup);
    app.app()
        .set_surface_state(popup.id(), SurfaceState::Closed);
    app.frame();
}

fn press(app: &mut Harness, window: &WindowHandle) {
    let mut surface = app.surface(window.id());
    surface.frame();
    surface.click(AT);
}

#[test]
fn a_path_arrives_after_the_view_that_asked_is_gone() {
    apart("a_path_arrives_after_the_view_that_asked_is_gone", |bus| {
        assert!(dialogs_supported());
        let desktop = desktop(bus);
        let (heard, shows) = (Heard::default(), Rc::new(RefCell::new(None)));
        let (ear, slot) = (Rc::clone(&heard), Rc::clone(&shows));
        let mut app = Harness::new(20.0, 20.0, 1.0, move || {
            let on = RwSignal::new(true);
            *slot.borrow_mut() = Some(on.clone());
            show(move || on.get(), move || asks(&ear))
        });
        app.frame();
        app.click(AT);
        desktop.expect("OpenFile");
        let shows = shows.take().expect("the view was built");
        shows.set(false);
        app.frame();
        let uri = "file:///home/ada/My%20%C3%A9t%C3%A9.txt";
        desktop.person.send(Some(uri)).expect("the portal waits");
        let path = PathBuf::from("/home/ada/My \u{e9}t\u{e9}.txt");
        let answer = answer(&heard, || drop(app.frame()));
        assert!(answer == DialogResult::Chosen(path));
    });
}

#[test]
fn a_dialog_goes_with_its_window_and_not_with_a_popup() {
    apart(
        "a_dialog_goes_with_its_window_and_not_with_a_popup",
        |bus| {
            let desktop = desktop(bus);
            let heard = Heard::default();
            let mut app = Harness::new(20.0, 20.0, 1.0, panel);
            app.app().set_capabilities([
                Capability::SeveralWindows,
                Capability::Toplevel,
                Capability::Popup,
            ]);
            let (window, popup) = menu(&mut app, &heard);

            choose_from_menu(&mut app, &window, &popup);
            desktop.expect("OpenFile");
            desktop
                .person
                .send(Some("file:///a"))
                .expect("the portal waits");
            let chosen = answer(&heard, || drop(app.frame()));
            assert!(chosen == DialogResult::Chosen("/a".into()));

            desktop.person.send(None).expect("the portal waits");
            choose_from_menu(&mut app, &window, &popup);
            desktop.expect("OpenFile");
            app.app()
                .set_surface_state(window.id(), SurfaceState::Closed);
            assert_eq!(
                answer(&heard, || drop(app.frame())),
                DialogResult::Cancelled
            );
            desktop.expect("Close");
        },
    );
}

#[test]
fn a_dialog_of_the_first_window_goes_with_it_while_another_stays() {
    let name = "a_dialog_of_the_first_window_goes_with_it_while_another_stays";
    apart(name, |bus| {
        let desktop = desktop(bus);
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        let mut app = Harness::new(20.0, 20.0, 1.0, move || asks(&ear));
        let other = app.app().open_surface(small(), panel);
        app.frame();
        desktop.person.send(None).expect("the portal waits");
        app.click(AT);
        desktop.expect("OpenFile");
        let first = app.app().root_surface();
        app.app().set_surface_state(first, SurfaceState::Closed);
        let turn = || drop(app.surface(other.id()).frame());
        assert_eq!(answer(&heard, turn), DialogResult::Cancelled);
        desktop.expect("Close");
    });
}

#[test]
fn a_dialog_goes_with_the_app() {
    apart("a_dialog_goes_with_the_app", |bus| {
        let desktop = desktop(bus);
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        let mut app = Harness::new(20.0, 20.0, 1.0, move || asks(&ear));
        app.frame();
        desktop.person.send(None).expect("the portal waits");
        app.click(AT);
        desktop.expect("OpenFile");
        drop(app);
        desktop.expect("Close");
        assert!(heard.borrow().is_empty());
    });
}

#[test]
fn a_desktop_without_a_bus_says_so() {
    apart("a_desktop_without_a_bus_says_so", |_| {
        let heard = Heard::default();
        let ear = Rc::clone(&heard);
        let mut app = Harness::new(20.0, 20.0, 1.0, move || asks(&ear));
        app.frame();
        app.click(AT);
        let answer = answer(&heard, || drop(app.frame()));
        assert_eq!(answer, DialogResult::Failed(DialogError::Unavailable));
    });
}
