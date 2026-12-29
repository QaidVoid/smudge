//! Drags between clients, and between those and what Smudge draws.

use std::fs;
use std::io::{PipeReader, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use consumer_compositor::CursorIcon;
use consumer_compositor::launcher::Program;
use smithay::backend::input::{ButtonState, KeyState};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, event_created_child};

use crate::{Desk, ESCAPE, F3, GREEN, LOGO, OUTPUT, RED, Told, buffer};

const TEXT: &str = "text/plain;charset=utf-8";
const FILES: &str = "text/uri-list";

/// A place on the first window, and one on the second alone.
const ON_FIRST: (i32, i32) = (40, 100);
const ON_SECOND: (i32, i32) = (240, 170);

/// Places on the panel and on nothing.
const ON_PANEL: (i32, i32) = (200, OUTPUT.1 - 10);
const NOWHERE: (i32, i32) = (380, 220);

/// An empty part of the panel beside that place.
const LIT: ((i32, i32), (i32, i32)) = ((160, OUTPUT.1 - 14), (8, 8));

/// What a client heard of drags.
#[derive(Default)]
pub struct Drags {
    /// What is offered over a surface of the client.
    offer: Option<WlDataOffer>,
    is_over: bool,
    place: (f64, f64),
    drops: usize,
    /// What the client gives away, and whether it keeps others waiting for it.
    gives: String,
    waits: bool,
    asked: Vec<OwnedFd>,
    cancels: usize,
    finishes: usize,
    action: Option<DndAction>,
}

impl Dispatch<WlDataDevice, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        let drags = &mut told.drags;
        match event {
            wl_data_device::Event::DataOffer { .. } => told.offered.clear(),
            wl_data_device::Event::Enter {
                serial, x, y, id, ..
            } => {
                (drags.is_over, drags.place) = (true, (x, y));
                if let Some(offer) = &id {
                    offer.accept(serial, told.offered.first().cloned());
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                }
                drags.offer = id;
            }
            wl_data_device::Event::Motion { x, y, .. } => drags.place = (x, y),
            wl_data_device::Event::Leave => drags.is_over = false,
            wl_data_device::Event::Drop => drags.drops += 1,
            _ => {}
        }
    }

    event_created_child!(Told, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            told.offered.push(mime_type);
        }
    }
}

impl Dispatch<WlDataSource, ()> for Told {
    fn event(
        told: &mut Told,
        _: &WlDataSource,
        event: wl_data_source::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        let drags = &mut told.drags;
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                drags.asked.push(fd);
                if !drags.waits {
                    drags.give();
                }
            }
            wl_data_source::Event::Cancelled => drags.cancels += 1,
            wl_data_source::Event::DndFinished => drags.finishes += 1,
            wl_data_source::Event::Action {
                dnd_action: WEnum::Value(action),
            } => drags.action = Some(action),
            _ => {}
        }
    }
}

impl Drags {
    fn give(&mut self) {
        for fd in self.asked.drain(..) {
            let mut pipe = fs::File::from(fd);
            pipe.write_all(self.gives.as_bytes()).expect("it is read");
        }
    }
}

impl Desk {
    /// Lets a client drag something from a place on its window, with a red
    /// picture beside the pointer.
    fn pull(&mut self, client: usize, from: (i32, i32), kind: &str, gives: &str) -> WlSurface {
        self.point(from.0, from.1);
        self.button(ButtonState::Pressed);
        self.rest();
        let client = &mut self.clients[client];
        let handle = client.queue.handle();
        let source = client.clipboards.create_data_source(&handle, ());
        source.offer(kind.to_owned());
        source.set_actions(DndAction::Copy);
        let icon = client.compositor.create_surface(&handle, ());
        let press = client.told.serials.last().expect("the press");
        let device = &client.clipboard;
        device.start_drag(Some(&source), &client.surface, Some(&icon), *press);
        let pixels = buffer(&client.shm, (10, 10), RED, &handle);
        icon.attach(Some(&pixels), 0, 0);
        icon.commit();
        client.told.drags.gives = gives.to_owned();
        self.rest();
        icon
    }

    fn move_to(&mut self, (x, y): (i32, i32)) {
        self.point(x, y);
        self.rest();
    }

    fn release(&mut self) {
        self.button(ButtonState::Released);
        self.rest();
    }

    /// Lets a client ask for what was dropped on it, and returns that.
    fn received(&mut self, client: usize) -> String {
        let (mut answer, end) = std::io::pipe().expect("a pipe");
        let told = &self.clients[client].told;
        let offer = told.drags.offer.clone().expect("an offer");
        offer.receive(told.offered[0].clone(), end.as_fd());
        let connection = &self.clients[client].connection;
        connection.flush().expect("it is connected");
        drop(end);
        self.rest();
        offer.finish();
        self.rest();
        read(&mut answer)
    }

    fn with_opener(opener: &str) -> Desk {
        let mut desk = Desk::new(1.0);
        desk.compositor.open_files_with(opener);
        desk.compositor.open_panel(|| "12:34".to_owned());
        desk.open("One");
        desk
    }

    /// Opens the launcher and drags its only program to a place.
    fn pull_program(&mut self, command: &str, to: (i32, i32)) {
        let program = Program {
            name: "Program".to_owned(),
            command: command.to_owned(),
        };
        self.compositor.offer_programs(vec![program], "none");
        self.key_goes(LOGO, KeyState::Pressed);
        self.key(F3);
        self.key_goes(LOGO, KeyState::Released);
        self.rest();
        self.move_to((80, 105));
        self.button(ButtonState::Pressed);
        self.rest();
        self.move_to((90, 105));
        self.move_to(to);
    }
}

fn read(pipe: &mut PipeReader) -> String {
    let mut text = String::new();
    pipe.read_to_string(&mut text).expect("text");
    text
}

/// Names a file of a test that is not there yet, and the list that names it.
fn missing(test: &str) -> (PathBuf, String) {
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("dropped {test}"));
    let _ = fs::remove_file(&file);
    let path = file.display().to_string().replace(' ', "%20");
    (file, format!("file://{path}\r\n"))
}

fn wait_for(file: &Path) {
    let start = Instant::now();
    while !file.exists() {
        assert!(start.elapsed() < Duration::from_secs(10), "it never opened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_client_drags_something_to_another_one() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    let icon = desk.pull(1, ON_SECOND, TEXT, "a note");
    assert_eq!(desk.compositor.cursor(), Some(CursorIcon::Grabbing));
    desk.move_to(ON_FIRST);
    let (x, y) = ON_FIRST;
    assert_eq!(desk.shown(RED), (x, y, x + 10, y + 10));
    let drags = &desk.clients[0].told.drags;
    assert!(drags.is_over);
    assert_eq!(drags.place, (20.0, 50.0));
    assert!(
        !desk.clients[0].told.has_pointer,
        "it hears of the drag alone"
    );

    let client = &desk.clients[1];
    let pixels = buffer(&client.shm, (10, 10), RED, &client.queue.handle());
    icon.attach(Some(&pixels), 7, -4);
    icon.commit();
    desk.rest();
    assert_eq!(desk.shown(RED), (x + 7, y - 4, x + 17, y + 6));

    desk.release();
    assert_eq!(desk.clients[0].told.drags.drops, 1);
    assert_eq!(desk.shown_or_none(RED), None);
    assert_eq!(desk.received(0), "a note");
    let source = &desk.clients[1].told.drags;
    assert_eq!((source.finishes, source.cancels), (1, 0));
    assert_eq!(source.action, Some(DndAction::Copy));
    assert_ne!(desk.compositor.cursor(), Some(CursorIcon::Grabbing));
    assert!(desk.clients[0].told.has_pointer);
}

#[test]
fn a_drag_ends_without_a_drop_by_escape_or_when_the_screen_loses_the_mouse() {
    for by_key in [true, false] {
        let mut desk = Desk::new(1.0);
        desk.open("One");
        desk.open("Two");
        desk.pull(1, ON_SECOND, TEXT, "a note");
        desk.move_to(ON_FIRST);
        match by_key {
            true => desk.key(ESCAPE),
            false => desk.compositor.release_buttons(0),
        }
        desk.rest();
        assert_eq!(desk.clients[0].told.drags.drops, 0);
        assert!(!desk.clients[0].told.drags.is_over);
        assert_eq!(desk.clients[1].told.drags.cancels, 1);
        assert_eq!(desk.clients[1].told.keys, [], "Escape is for the drag");
        assert_eq!(desk.shown_or_none(RED), None);
        if by_key {
            desk.release();
        }
        desk.click(ON_FIRST, consumer_compositor::LEFT_BUTTON);
        assert_eq!(desk.clients[0].told.buttons, [true, false]);
    }
}

#[test]
fn a_drag_ends_with_the_client_that_began_it() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    desk.pull(1, ON_SECOND, TEXT, "a note");
    desk.move_to(ON_FIRST);
    desk.clients.pop();
    desk.rest();
    desk.release();
    assert_ne!(desk.compositor.cursor(), Some(CursorIcon::Grabbing));
    desk.click(ON_FIRST, consumer_compositor::LEFT_BUTTON);
    assert_eq!(desk.clients[0].told.buttons, [true, false]);
}

#[test]
fn a_file_from_a_client_opens_when_it_falls_on_the_panel() {
    let mut desk = Desk::with_opener("touch");
    let (file, list) = missing("early");
    let plain = desk.area(LIT.0, LIT.1);
    desk.pull(0, ON_FIRST, FILES, &list);
    desk.move_to(ON_PANEL);
    assert!(desk.area(LIT.0, LIT.1) != plain, "the panel lights up");
    desk.move_to(ON_FIRST);
    assert!(desk.area(LIT.0, LIT.1) == plain);
    desk.move_to(ON_PANEL);
    desk.release();
    wait_for(&file);
    desk.rest();
    assert!(desk.area(LIT.0, LIT.1) == plain);
}

#[test]
fn a_file_that_its_client_names_after_the_drop_still_opens() {
    let mut desk = Desk::with_opener("touch");
    let (file, list) = missing("late");
    desk.pull(0, ON_FIRST, FILES, &list);
    desk.clients[0].told.drags.waits = true;
    desk.move_to(ON_PANEL);
    desk.release();
    assert!(!file.exists());
    desk.clients[0].told.drags.give();
    desk.rest();
    wait_for(&file);
}

#[test]
fn a_file_opens_nowhere_when_its_drag_is_cancelled_or_falls_on_nothing() {
    let mut desk = Desk::with_opener("touch");
    let (file, list) = missing("cancelled");
    let plain = desk.area(LIT.0, LIT.1);
    for by_key in [true, false] {
        desk.pull(0, ON_FIRST, FILES, &list);
        desk.move_to(ON_PANEL);
        match by_key {
            true => desk.key(ESCAPE),
            false => desk.move_to(NOWHERE),
        }
        desk.rest();
        assert!(desk.area(LIT.0, LIT.1) == plain);
        desk.release();
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(!file.exists());
}

#[test]
fn a_program_of_the_launcher_gives_a_client_its_command() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    let around = ((22, 70), (28, 60));
    assert_eq!(desk.look(around.0, around.1), [GREEN]);
    desk.pull_program("foot --server", ON_FIRST);
    assert_eq!(desk.compositor.cursor(), Some(CursorIcon::Grabbing));
    assert!(desk.clients[0].told.drags.is_over);
    assert_ne!(desk.look(around.0, around.1), [GREEN], "its name shows");
    desk.release();
    assert_eq!(desk.look(around.0, around.1), [GREEN]);
    assert!(!desk.clients[0].told.has_keys, "the launcher is open");
    assert_eq!(desk.clients[0].told.drags.drops, 1);
    assert_eq!(desk.received(0), "foot --server");
    assert!(desk.clients[0].told.has_keys, "the launcher closed");
    assert_ne!(desk.compositor.cursor(), Some(CursorIcon::Grabbing));
}

#[test]
fn a_program_that_is_dragged_to_nothing_can_be_dragged_again() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    for by_key in [true, false] {
        desk.pull_program("one", NOWHERE);
        if by_key {
            desk.key(ESCAPE);
            desk.rest();
        }
        assert_eq!(
            desk.compositor.cursor() == Some(CursorIcon::Grabbing),
            !by_key
        );
        desk.release();
        assert_eq!(desk.clients[0].told.drags.drops, 0);
        desk.key(ESCAPE);
        desk.rest();
    }
    desk.pull_program("two", ON_FIRST);
    desk.release();
    assert_eq!(desk.received(0), "two");
}
