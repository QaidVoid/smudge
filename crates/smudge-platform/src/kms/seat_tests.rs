use std::cell::RefCell;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Weak;

use smudge_core::input::Handled;
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_core::window;

use super::super::fake::{Asked, FakeCard, monitor};
use super::super::input::{About, Raw};
use super::super::tests::keys;
use super::super::{Kiosk, KmsOptions};
use super::*;
use crate::bus::login::fake::{FakeLogin, is_closed};

const CARD: Number = (226, 0);
const KEYBOARD: Number = (13, 64);
const KEY_A: u16 = 30;

thread_local! {
    /// The cards that were made of descriptors, oldest first, as long as they are open.
    static CARDS: RefCell<Vec<Weak<FakeCard>>> = const { RefCell::new(Vec::new()) };
    /// The connectors that a new card has a monitor on.
    static CONNECTORS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn make_card(file: OwnedFd) -> io::Result<Rc<dyn Card>> {
    let mut card = FakeCard::new(80, 60);
    card.file = Some(file);
    card.monitors.replace(monitors());
    let card = Rc::new(card);
    CARDS.with_borrow_mut(|cards| cards.push(Rc::downgrade(&card)));
    Ok(card)
}

fn monitors() -> Vec<super::super::Monitor> {
    CONNECTORS.with_borrow(|names| names.iter().map(|name| monitor(name, 80, 60)).collect())
}

/// Returns the card that is open.
fn card() -> Option<Rc<FakeCard>> {
    let open =
        CARDS.with_borrow(|cards| cards.iter().filter_map(Weak::upgrade).collect::<Vec<_>>());
    assert!(open.len() < 2, "an old card stays open");
    open.into_iter().next()
}

/// A keyboard whose words come through a socket.
struct Wire(UnixStream);

fn make_keyboard(file: OwnedFd) -> io::Result<Box<dyn Source>> {
    let stream = UnixStream::from(file);
    stream.set_nonblocking(true)?;
    Ok(Box::new(Wire(stream)))
}

impl Source for Wire {
    fn fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }

    fn about(&self) -> About {
        About::default()
    }

    fn grab(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn read(&mut self, out: &mut Vec<Raw>) -> io::Result<()> {
        let mut words = [0; 64];
        let count = self.0.read(&mut words)?;
        out.extend(words[..count].iter().map(|pressed| Raw {
            kind: 1,
            code: KEY_A,
            value: i32::from(*pressed),
            time: Duration::ZERO,
        }));
        Ok(())
    }
}

/// A machine with a card and a keyboard, as folders.
struct Folders(PathBuf);

impl Folders {
    fn new() -> Folders {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("smudge-seat-{}-{next}", std::process::id());
        let folders = Folders(std::env::temp_dir().join(name));
        folders.write("drm/card0/dev", "226:0");
        folders.write("drm/card0-HDMI-A-1/status", "connected");
        folders.write("input/event0/dev", "13:64");
        folders
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.0.join(file);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
        std::fs::write(file, text).expect("a file");
    }

    fn machine(&self) -> Machine {
        Machine {
            classes: self.0.clone(),
            known: self.0.join("known"),
            devices: self.0.join("dev"),
            seat: "seat0".into(),
        }
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Desk {
    kiosk: Kiosk,
    manager: FakeLogin,
    folders: Folders,
    typed: RwSignal<String>,
    /// The names of the monitors, at each time that the app was told.
    monitors: Rc<RefCell<Vec<Vec<String>>>>,
    _follow: RenderEffect,
}

impl Desk {
    fn new(manager: FakeLogin) -> Desk {
        CARDS.take();
        CONNECTORS.set(vec!["HDMI-A-1"]);
        let folders = Folders::new();
        let seat = Seat::at(
            folders.machine(),
            manager.sockets(),
            make_card,
            make_keyboard,
        );
        let mut seat = seat.expect("the login manager gives the seat");
        seat.changes = None;
        let taken = seat.take_card(None).expect("there is a card");
        let typed = RwSignal::new(String::new());
        let (text, seen) = (typed.clone(), Rc::<RefCell<Vec<Vec<String>>>>::default());
        let told = Rc::clone(&seen);
        let follow = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&follow);
        let view = move || {
            *kept.borrow_mut() = Some(RenderEffect::new(move || {
                let names = window::outputs().into_iter().filter_map(|one| one.name);
                told.borrow_mut().push(names.collect());
            }));
            panel().focusable().autofocus().on_key(move |key| {
                if let (true, Some(new)) = (key.pressed, &key.text) {
                    text.update(|text| text.push_str(new));
                }
                Handled::Yes
            })
        };
        let options = KmsOptions::default();
        let kiosk = Kiosk::open(options, keys(), seat, taken, view, |_| {});
        let mut kiosk = kiosk.expect("an app in memory starts");
        kiosk.look();
        let mut desk = Desk {
            kiosk,
            manager,
            folders,
            typed,
            monitors: seen,
            _follow: follow.take().expect("the view was built"),
        };
        desk.settle();
        desk
    }

    /// Lets the app do all that there is to do.
    fn settle(&mut self) {
        for _ in 0..6 {
            self.kiosk.next = Instant::now();
            self.kiosk.turn();
            if let Some(card) = card() {
                card.refresh();
            }
            let soon = Instant::now() + Duration::from_millis(5);
            self.kiosk.sleep(Some(soon)).expect("it can wait");
        }
    }

    /// Waits until the app has done something, which the login manager or time brings.
    fn wait(&mut self, what: &str, mut is_done: impl FnMut(&mut Desk) -> bool) {
        for _ in 0..1000 {
            if is_done(self) {
                return;
            }
            self.settle();
        }
        panic!("{what} never comes");
    }

    fn type_on(&mut self, mut end: &UnixStream) {
        let _ = end.write_all(&[1, 0]);
        self.settle();
    }

    fn typed(&self) -> String {
        self.typed.get()
    }
}

/// Returns what a card was asked for first, which has to be a mode and with it the whole
/// picture.
fn first_frames() -> Vec<Asked> {
    let asked = card().expect("a card is open").asked();
    assert_eq!(asked.first(), Some(&Asked::Mode(0)), "{asked:?}");
    asked
}

#[test]
fn the_login_manager_gives_the_card_and_the_keyboard() {
    let mut desk = Desk::new(FakeLogin::start());
    let calls = ["TakeControl 0", "TakeDevice 226:0", "TakeDevice 13:64"];
    assert_eq!(desk.manager.calls(3), calls);
    first_frames();
    desk.type_on(&desk.manager.end_of(KEYBOARD));
    assert_eq!(desk.typed(), "a");
    desk.kiosk.finish().expect("the app ends");
    assert_eq!(desk.manager.calls(1), ["ReleaseControl"]);
    assert!(is_closed(&desk.manager.end_of(CARD)));
}

#[test]
fn devices_that_start_paused_wait_until_they_go_on() {
    let manager = FakeLogin::start();
    manager.state().pauses = true;
    manager.state().hides = true;
    let mut desk = Desk::new(manager);
    assert!(card().is_none(), "nothing shows");
    let old = [CARD, KEYBOARD].map(|number| desk.manager.end_of(number));
    assert!(old.iter().all(is_closed));
    desk.manager.resume(KEYBOARD);
    desk.manager.resume(CARD);
    desk.wait("the card", |_| card().is_some());
    first_frames();
    desk.wait("the letter", |desk| {
        desk.type_on(&desk.manager.end_of(KEYBOARD));
        !desk.typed().is_empty()
    });
}

#[test]
fn a_pause_is_answered_after_the_last_frame_and_only_when_asked() {
    let mut desk = Desk::new(FakeLogin::start());
    desk.manager.calls(3);
    for (why, answers) in [("pause", true), ("force", false)] {
        let old = desk.manager.end_of(CARD);
        let last = card().expect("a card is open");
        last.asked();
        desk.manager.pause(CARD, why);
        desk.wait("the pause", |desk| desk.kiosk.card.is_none());
        let expected = if answers {
            vec![Asked::DropControl]
        } else {
            vec![]
        };
        assert_eq!(last.asked(), expected);
        drop(last);
        assert!(is_closed(&old), "{why}");
        let answer = ["PauseDeviceComplete 226:0"];
        assert_eq!(
            desk.manager.calls(usize::from(answers)),
            &answer[..usize::from(answers)]
        );
        desk.settle();
        assert!(card().is_none());
        desk.manager.resume(CARD);
        desk.wait("the card", |_| card().is_some());
        first_frames();
    }
}

#[test]
fn a_key_that_is_held_when_its_keyboard_pauses_is_let_go() {
    let mut desk = Desk::new(FakeLogin::start());
    let end = desk.manager.end_of(KEYBOARD);
    (&end).write_all(&[1]).expect("it is open");
    desk.settle();
    desk.manager.pause(KEYBOARD, "force");
    desk.wait("the pause", |desk| desk.kiosk.devices[0].source.is_none());
    assert!(is_closed(&end));
    desk.manager.resume(KEYBOARD);
    desk.wait("the keyboard", |desk| {
        desk.kiosk.devices[0].source.is_some()
    });
    desk.type_on(&desk.manager.end_of(KEYBOARD));
    assert_eq!(desk.typed(), "aa");
}

#[test]
fn a_card_that_is_gone_is_taken_anew_when_it_is_back() {
    let mut desk = Desk::new(FakeLogin::start());
    desk.manager.calls(3);
    let old = desk.manager.end_of(CARD);
    let class = desk.folders.0.join("drm");
    let away = desk.folders.0.join("away");
    std::fs::rename(&class, &away).expect("the card goes");
    desk.manager.pause(CARD, "gone");
    desk.wait("the end", |desk| desk.kiosk.card_node.is_none());
    assert!(is_closed(&old) && card().is_none());
    desk.manager.resume(CARD);
    desk.settle();
    assert!(card().is_none(), "nobody has that device");
    assert_eq!(desk.manager.calls(0), Vec::<String>::new());
    std::fs::rename(&away, &class).expect("the card comes back");
    desk.kiosk.look();
    desk.settle();
    assert_eq!(desk.manager.calls(1), ["TakeDevice 226:0"]);
    first_frames();
}

#[test]
fn a_lost_login_manager_is_found_again() {
    let mut desk = Desk::new(FakeLogin::start());
    let takes = ["TakeControl 0", "TakeDevice 226:0", "TakeDevice 13:64"];
    assert_eq!(desk.manager.calls(3), takes);
    let old = [CARD, KEYBOARD].map(|number| desk.manager.end_of(number));
    desk.manager.state().refusals = 1;
    desk.manager.hang_up();
    desk.wait("the loss", |desk| desk.kiosk.seat.again().is_some());
    assert!(old.iter().all(is_closed) && card().is_none());
    desk.wait("the first try", |desk| desk.manager.connections() == 2);
    assert_eq!(desk.manager.calls(1), ["TakeControl 0"]);
    assert!(card().is_none(), "another program has the seat");
    desk.wait("the second try", |_| card().is_some());
    assert_eq!(desk.manager.calls(3), takes);
    first_frames();
    desk.type_on(&desk.manager.end_of(KEYBOARD));
    assert_eq!(desk.typed(), "a");
    desk.manager.state().pauses = true;
    desk.manager.hang_up();
    desk.wait("the third connection", |desk| {
        desk.manager.connections() == 4 && desk.kiosk.seat.again().is_none()
    });
    assert_eq!(desk.manager.calls(3), takes);
    desk.settle();
    assert!(card().is_none(), "both are paused");
    desk.manager.resume(CARD);
    desk.wait("the card", |_| card().is_some());
    first_frames();
}

#[test]
fn monitors_come_and_go() {
    let mut desk = Desk::new(FakeLogin::start());
    let own = card().expect("a card is open");
    own.asked();
    let mut plug = |names: Vec<&'static str>| {
        CONNECTORS.set(names);
        own.monitors.replace(monitors());
        desk.kiosk.look();
        desk.settle();
        own.asked()
    };
    assert_eq!(plug(vec!["HDMI-A-1", "DP-1"]), [], "the app stays");
    assert_eq!(plug(vec!["DP-1"])[0], Asked::Mode(0), "it moves");
    assert_eq!(plug(vec![]), [], "it has nowhere to show");
    assert_eq!(plug(vec!["HDMI-A-1"])[0], Asked::Mode(0));
    assert_eq!(plug(vec!["HDMI-A-1"]), [], "nothing changed");
    let names: Vec<Vec<String>> = desk.monitors.take();
    let expected: [&[&str]; 5] = [
        &["HDMI-A-1"],
        &["HDMI-A-1", "DP-1"],
        &["DP-1"],
        &[],
        &["HDMI-A-1"],
    ];
    assert_eq!(names, expected);
}

#[test]
fn a_keyboard_that_is_plugged_in_types() {
    let mut desk = Desk::new(FakeLogin::start());
    desk.folders.write("input/event7/dev", "13:71");
    desk.kiosk.look();
    desk.type_on(&desk.manager.end_of((13, 71)));
    assert_eq!(desk.typed(), "a");
    std::fs::remove_dir_all(desk.folders.0.join("input/event7")).expect("it goes");
    desk.kiosk.look();
    assert!(is_closed(&desk.manager.end_of((13, 71))));
    assert_eq!(desk.kiosk.devices.len(), 1);
}

#[test]
fn the_terminal_switches_through_the_login_manager() {
    let mut desk = Desk::new(FakeLogin::start());
    desk.manager.calls(3);
    desk.kiosk.inputs.terminal = Some(2);
    desk.settle();
    assert_eq!(desk.manager.calls(1), ["SwitchTo 2"]);
    assert!(
        desk.kiosk.seat.login().is_some(),
        "a refusal changes nothing"
    );
}

/// Returns what stands in the way of the seat of `folders`.
fn refusal(folders: &Folders, manager: &FakeLogin) -> String {
    let seat = Seat::at(
        folders.machine(),
        manager.sockets(),
        make_card,
        make_keyboard,
    );
    let taken = seat.and_then(|mut seat| seat.take_card(None));
    taken.err().expect("nothing is there").to_string()
}

#[test]
fn a_program_without_permission_hears_what_is_missing() {
    let (folders, manager) = (Folders::new(), FakeLogin::start());
    manager.state().knows_nobody = true;
    let text = refusal(&folders, &manager);
    for part in [
        "dev/dri/card0",
        "No such file",
        "no login manager knows this program",
    ] {
        assert!(text.contains(part), "{text}");
    }
    manager.state().knows_nobody = false;
    manager.state().refusals = 1;
    let text = refusal(&folders, &manager);
    assert!(text.contains("another program has it"), "{text}");
}

#[test]
fn a_card_that_shows_nothing_is_given_back() {
    fn no_card(_: OwnedFd) -> io::Result<Rc<dyn Card>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    let (folders, manager) = (Folders::new(), FakeLogin::start());
    let seat = Seat::at(folders.machine(), manager.sockets(), no_card, make_keyboard);
    let mut seat = seat.expect("the login manager gives the seat");
    assert!(seat.take_card(None).is_err());
    let calls = ["TakeControl 0", "TakeDevice 226:0", "ReleaseDevice 226:0"];
    assert_eq!(manager.calls(3), calls);
}

#[test]
fn the_keys_are_kept_from_the_terminal_only_without_a_login_manager() {
    fn stubborn(file: OwnedFd) -> io::Result<Box<dyn Source>> {
        struct Stubborn(OwnedFd);
        impl Source for Stubborn {
            fn fd(&self) -> BorrowedFd<'_> {
                self.0.as_fd()
            }
            fn about(&self) -> About {
                About::default()
            }
            fn grab(&mut self) -> io::Result<()> {
                Err(io::ErrorKind::ResourceBusy.into())
            }
            fn read(&mut self, _: &mut Vec<Raw>) -> io::Result<()> {
                Ok(())
            }
        }
        Ok(Box::new(Stubborn(file)))
    }
    let (folders, manager) = (Folders::new(), FakeLogin::start());
    let keeps = |sockets| {
        let seat = Seat::at(folders.machine(), sockets, make_card, stubborn);
        let seat = seat.expect("nothing stands in the way");
        let (file, _) = UnixStream::pair().expect("a pair");
        seat.open_source(file.into()).is_err()
    };
    assert!(keeps(Vec::new()));
    assert!(!keeps(manager.sockets()));
}

#[test]
fn a_seat_whose_card_shows_another_program_is_left_alone() {
    fn taken(file: OwnedFd) -> io::Result<Rc<dyn Card>> {
        let card = FakeCard::new(80, 60);
        drop(file);
        card.taken.set(true);
        Ok(Rc::new(card))
    }
    let (folders, manager) = (Folders::new(), FakeLogin::start());
    folders.write("dev/dri/card0", "");
    let seat = Seat::at(folders.machine(), manager.sockets(), taken, make_keyboard);
    let text = seat.err().expect("the card is taken").to_string();
    assert!(text.contains("another program shows something"), "{text}");
    assert_eq!(
        manager.calls(0),
        Vec::<String>::new(),
        "nobody took control"
    );
}

#[test]
fn a_desktop_is_left_alone() {
    let in_desktop = |name: &str| (name == "DISPLAY").then(|| ":0".to_owned());
    let text = leave_desktops_alone(in_desktop).expect_err("a desktop runs");
    assert!(text.to_string().contains("which DISPLAY names"), "{text}");
    assert!(leave_desktops_alone(|_| Some(String::new())).is_ok());
}
