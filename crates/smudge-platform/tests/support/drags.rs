//! What a person drags out of an app, on a compositor that a check scripts and into
//! another program on a real one.

use std::fs;
use std::io::Read;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::ExitCode;

use smudge_core::drag::{DragActions, DragPayload};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Size};
use smudge_core::style::{pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, Capability, WindowAttributes};
use smudge_platform::run_with;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{self, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, ZwlrLayerSurfaceV1,
};
use wayland_server::Resource;
use wayland_server::protocol::wl_data_device_manager::DndAction;
use wayland_server::protocol::wl_keyboard::KeyState;
use wayland_server::protocol::wl_pointer::ButtonState;

use crate::data::{compositor, said_of_drags};
use crate::layers::{assert_says, exit, listen_for, said, settle, shown, start_with};
use crate::linux::{Check, this};
use crate::scripted::{Desk, Scripted};
use crate::server::{Client, Wayland, in_time, wait_for};

/// The checks of this module by their names.
pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_drag_begins_with_the_press_and_goes_through_the_windows_of_the_app",
        a_drag_begins_with_the_press_and_goes_through_the_windows_of_the_app,
    ),
    (
        "another_program_ends_a_drag_of_the_app",
        another_program_ends_a_drag_of_the_app,
    ),
    (
        "a_drag_stays_in_the_app_where_the_compositor_cannot_run_it",
        a_drag_stays_in_the_app_where_the_compositor_cannot_run_it,
    ),
    (
        "escape_ends_a_drag_that_the_compositor_runs",
        escape_ends_a_drag_that_the_compositor_runs,
    ),
    (
        "a_dragged_wayland_window_content_reaches_another_program",
        a_dragged_wayland_window_content_reaches_another_program,
    ),
];

/// The variable that says what the app drags.
pub(crate) const CONTENT: &str = "SMUDGE_CHECK_CONTENT";

/// The color of what a person can drag, as blue, green and red.
const RED: [u8; 3] = [0, 0, 255];

/// Starts an app with two windows, which the surfaces 0 and 1 are, that drags
/// `content`. Its errors go to the file that this returns too.
fn start(name: &str, content: &str) -> (Scripted, Client, PathBuf) {
    let compositor = compositor(name, 1);
    let errors = compositor.write("errors", b"");
    let mut client = start_with(&compositor, "drags", |command| {
        let log = fs::File::create(&errors).expect("the directory is writable");
        command.env(CONTENT, content);
        command.stderr(log);
    });
    shown(&compositor, 0);
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    (compositor, client, errors)
}

/// Presses the button numbered `code` with `serial`, or releases it.
fn button(desk: &mut Desk, serial: u32, code: u32, state: ButtonState) {
    desk.point(0, |pointer, _| pointer.button(serial, 0, code, state));
}

const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;

/// Presses the source and moves on far enough for a drag.
fn pull(desk: &mut Desk, serial: u32) {
    desk.point(0, |pointer, surface| pointer.enter(1, surface, 5.0, 5.0));
    button(desk, serial, LEFT, ButtonState::Pressed);
    desk.point(0, |pointer, _| pointer.motion(0, 25.0, 5.0));
}

/// Takes the pointer away, as a compositor does that runs a drag.
fn leave(desk: &mut Desk) {
    desk.point(0, |pointer, surface| pointer.leave(2, surface));
}

/// Waits until the app asked for as many drags.
fn asked(compositor: &Scripted, count: usize) {
    compositor.wait("the app asks for no drag", move |desk| {
        (desk.data.started.len() == count).then_some(())
    });
}

fn a_drag_begins_with_the_press_and_goes_through_the_windows_of_the_app() -> Result<(), String> {
    let (compositor, mut client, errors) = start("drag-own", "files");
    compositor.with(|desk| pull(desk, 41));
    asked(&compositor, 1);
    compositor.with(leave);
    let icon = compositor.wait("no picture is beside the pointer", |desk| {
        let icon = desk.data.started[0].icon.clone().expect("a picture");
        let mut each = desk.surfaces.iter();
        each.find(|one| one.is(&icon))?.picture.clone()
    });
    assert_eq!(icon.size, (12, 8));
    assert_eq!(icon.pixels[..4], [30, 30, 200, 255]);
    compositor.with(|desk| {
        let started = &desk.data.started[0];
        assert!(desk.surfaces[0].is(&started.origin));
        assert_eq!(started.serial, 41);
    });
    let allows = format!("allows {:?}", DndAction::Copy | DndAction::Move);
    assert_eq!(said_of_drags(&compositor), [allows], "links are left out");

    compositor.with(|desk| {
        desk.carry(1, (10.0, 60.0));
        desk.drag_on(11.0, 61.0);
        desk.drag_off();
        desk.carry(0, (12.0, 62.0));
        desk.drag_off();
        desk.carry(1, (13.0, 63.0));
    });
    assert_eq!(said(&compositor, &mut client), ["begins"]);
    compositor.with(Desk::let_go);
    assert_says(&client, &["second gets 7 at 13 63", "end true"]);
    assert_eq!(said(&compositor, &mut client), [""; 0]);
    let said = said_of_drags(&compositor);
    assert!(said[0].contains("x-smudge"), "{said:?}");
    assert_eq!(said.last().map(String::as_str), Some("finish"));
    compositor.with(|desk| {
        assert_eq!(desk.data.asked, [""; 0], "it never reads its own content");
        assert!(!desk.data.started[0].source.is_alive());
    });

    compositor.with(|desk| {
        pull(desk, 42);
        button(desk, 43, LEFT, ButtonState::Released);
    });
    assert_says(&client, &["begins", "miss", "end false"]);
    compositor.with(|desk| {
        desk.point(0, |pointer, surface| pointer.enter(1, surface, 5.0, 5.0));
        button(desk, 44, LEFT, ButtonState::Pressed);
        button(desk, 45, LEFT, ButtonState::Released);
    });
    assert_says(&client, &["clicked"]);
    let started = compositor.with(|desk| desk.data.started.len());
    assert_eq!(started, 1, "no drag begins after the release");
    let told = fs::read_to_string(errors).expect("the errors are there");
    assert!(told.contains("no press"), "{told}");
    assert!(client.finish());
    Ok(())
}

fn another_program_ends_a_drag_of_the_app() -> Result<(), String> {
    let (compositor, mut client, _) = start("drag-other", "text");
    let begin = |client: &Client, count| {
        compositor.with(|desk| pull(desk, 41));
        asked(&compositor, count);
        assert_says(client, &["begins"]);
        compositor.with(leave);
    };
    begin(&client, 1);
    compositor.with(|desk| {
        let source = &desk.data.started[0].source;
        source.action(DndAction::Copy);
        source.action(DndAction::Move);
        source.dnd_drop_performed();
    });
    assert_eq!(said(&compositor, &mut client), [""; 0], "it reads still");
    compositor.with(|desk| desk.data.started[0].source.dnd_finished());
    assert_says(&client, &["did Move", "end true"]);

    begin(&client, 2);
    compositor.with(|desk| {
        let source = &desk.data.started[1].source;
        source.action(DndAction::Move);
        source.dnd_drop_performed();
        source.cancelled();
    });
    assert_says(&client, &["end false"]);
    assert_eq!(said(&compositor, &mut client), [""; 0]);

    compositor.with(|desk| pull(desk, 41));
    asked(&compositor, 3);
    compositor.with(|desk| button(desk, 42, LEFT, ButtonState::Released));
    assert_says(&client, &["begins", "end false"]);
    settle(&compositor, &mut client);
    let is_left = |desk: &mut Desk| desk.data.started.iter().any(|one| one.source.is_alive());
    assert!(!compositor.with(is_left), "a source stays");
    begin(&client, 4);
    assert!(client.finish());
    Ok(())
}

fn a_drag_stays_in_the_app_where_the_compositor_cannot_run_it() -> Result<(), String> {
    let (compositor, mut client, errors) = start("drag-link", "link");
    let took = ["begins", "first gets 7 at 30 60", "end true"].repeat(2);
    let stays = |compositor: &Scripted, errors: &PathBuf, why: &str| {
        assert_eq!(compositor.with(|desk| desk.data.started.len()), 0);
        let told = fs::read_to_string(errors).expect("the errors are there");
        assert_eq!(told.matches(why).count(), 1, "{told}");
    };
    let drop = |desk: &mut Desk| {
        desk.point(0, |pointer, _| pointer.motion(0, 30.0, 100.0));
        button(desk, 42, LEFT, ButtonState::Released);
    };
    compositor.with(move |desk| {
        for _ in 0..2 {
            pull(desk, 41);
            drop(desk);
        }
    });
    assert_eq!(said(&compositor, &mut client), took);
    stays(&compositor, &errors, "no links");
    assert!(client.finish());

    let (compositor, mut client, errors) = start("drag-two", "text");
    let mut lines = Vec::new();
    for both in [[RIGHT, LEFT], [LEFT, RIGHT]] {
        compositor.with(move |desk| {
            desk.point(0, |pointer, surface| pointer.enter(1, surface, 5.0, 5.0));
            for (serial, code) in [(40, both[0]), (41, both[1])] {
                button(desk, serial, code, ButtonState::Pressed);
            }
            desk.point(0, |pointer, _| pointer.motion(0, 25.0, 5.0));
        });
        lines.extend(said(&compositor, &mut client));
        compositor.with(move |desk| {
            drop(desk);
            button(desk, 43, RIGHT, ButtonState::Released);
        });
    }
    lines.extend(said(&compositor, &mut client));
    assert_eq!(lines, took);
    stays(&compositor, &errors, "no press");
    assert!(client.finish());
    Ok(())
}

fn escape_ends_a_drag_that_the_compositor_runs() -> Result<(), String> {
    const ESCAPE: u32 = 1;
    let (compositor, mut client, _) = start("drag-escape", "text");
    compositor.with(|desk| {
        desk.focus(0, 5, 0);
        pull(desk, 41);
    });
    asked(&compositor, 1);
    compositor.with(|desk| {
        leave(desk);
        desk.type_at(0, |keyboard, _| {
            keyboard.key(6, 0, ESCAPE, KeyState::Pressed);
        });
    });
    assert_says(&client, &["begins", "end false"]);
    settle(&compositor, &mut client);
    assert!(compositor.with(|desk| !desk.data.started[0].source.is_alive()));
    assert!(client.finish());
    Ok(())
}

/// A program that takes what is dropped on it.
struct Taker {
    /// The types of the last offer.
    types: Vec<String>,
    /// The offer that is over it.
    over: Option<WlDataOffer>,
    /// Whether it takes what comes, and what it does with it.
    wants: Option<wl_data_device_manager::DndAction>,
    /// The offer that fell on it.
    dropped: Option<WlDataOffer>,
    /// Whether it has a size.
    is_placed: bool,
}

/// A surface of the check itself at the top right of the monitor on the left.
struct Place {
    queue: EventQueue<Taker>,
    taker: Taker,
}

impl Place {
    fn show(session: &Wayland) -> Place {
        const MISSING: &str = "the compositor has all that a drop needs";
        let (connection, globals) = session.own();
        let mut queue = connection.new_event_queue();
        let handle = queue.handle();
        let mut taker = Taker {
            types: Vec::new(),
            over: None,
            wants: None,
            dropped: None,
            is_placed: false,
        };
        let compositor: WlCompositor = globals.bind(&handle, 1..=1, ()).expect(MISSING);
        let layers: ZwlrLayerShellV1 = globals.bind(&handle, 1..=1, ()).expect(MISSING);
        let manager: WlDataDeviceManager = globals.bind(&handle, 3..=3, ()).expect(MISSING);
        let seat: WlSeat = globals.bind(&handle, 1..=1, ()).expect(MISSING);
        manager.get_data_device(&seat, &handle, ());
        let surface = compositor.create_surface(&handle, ());
        let output = first_output(globals, &handle);
        let name = String::from("taker");
        let layer =
            layers.get_layer_surface(&surface, Some(&output), Layer::Overlay, name, &handle, ());
        layer.set_size(SIDE, SIDE);
        layer.set_anchor(Anchor::Top | Anchor::Right);
        surface.commit();
        in_time(connection, || {
            while !taker.is_placed {
                queue.blocking_dispatch(&mut taker).expect(MISSING);
            }
        });
        let bytes = SIDE * SIDE * 4;
        let path = session.write("taker", &vec![0x80; bytes as usize]);
        let mut options = fs::OpenOptions::new();
        let file = options.read(true).write(true).open(path);
        let file = file.expect("it was written");
        let shm: WlShm = globals.bind(&handle, 1..=1, ()).expect(MISSING);
        let pool = shm.create_pool(file.as_fd(), bytes as i32, &handle, ());
        let side = SIDE as i32;
        let buffer = pool.create_buffer(0, side, side, side * 4, Format::Xrgb8888, &handle, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, side, side);
        surface.commit();
        in_time(connection, || queue.roundtrip(&mut taker)).expect(MISSING);
        Place { queue, taker }
    }

    /// Handles what the compositor said.
    fn catch_up(&mut self, session: &Wayland) {
        let (connection, _) = session.own();
        in_time(connection, || self.queue.roundtrip(&mut self.taker)).expect("it answers");
    }

    /// Waits until `ready`.
    fn wait(&mut self, session: &Wayland, what: &str, ready: impl Fn(&Taker) -> bool) {
        let done = wait_for(|| {
            self.catch_up(session);
            ready(&self.taker).then_some(())
        });
        assert!(done.is_some(), "{what}");
    }
}

/// The length of each side of the taker.
const SIDE: u32 = 200;

fn first_output(
    globals: &GlobalList,
    handle: &QueueHandle<Taker>,
) -> wayland_client::protocol::wl_output::WlOutput {
    let all = globals.contents().clone_list();
    let output = all.iter().find(|one| one.interface == "wl_output");
    let output = output.expect("a monitor").name;
    globals.registry().bind(output, 1, handle, ())
}

impl Dispatch<WlDataDevice, ()> for Taker {
    fn event(
        taker: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event;
        match event {
            Event::DataOffer { .. } => taker.types.clear(),
            Event::Enter { serial, id, .. } => {
                if let (Some(offer), Some(action)) = (&id, taker.wants) {
                    offer.accept(serial, taker.types.first().cloned());
                    offer.set_actions(action, action);
                }
                taker.over = id;
            }
            Event::Leave => taker.over = None,
            Event::Drop => taker.dropped = taker.over.take(),
            _ => {}
        }
    }

    event_created_child!(Taker, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for Taker {
    fn event(
        taker: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            taker.types.push(mime_type);
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Taker {
    fn event(
        taker: &mut Self,
        surface: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, .. } = event {
            surface.ack_configure(serial);
            taker.is_placed = true;
        }
    }
}

impl Dispatch<WlSeat, ()> for Taker {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wl_seat::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlRegistry, ()> for Taker {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Taker: WlCompositor);
delegate_noop!(Taker: WlDataDeviceManager);
delegate_noop!(Taker: ZwlrLayerShellV1);
delegate_noop!(Taker: WlShmPool);
delegate_noop!(Taker: ignore WlShm);
delegate_noop!(Taker: ignore WlBuffer);
delegate_noop!(Taker: ignore WlSurface);
delegate_noop!(Taker: ignore wayland_client::protocol::wl_output::WlOutput);

/// Reads what `offer` has under the name `kind`.
fn read(session: &Wayland, offer: &WlDataOffer, kind: &str) -> Vec<u8> {
    let (mut reader, writer) = std::io::pipe().expect("a pipe");
    offer.receive(kind.to_owned(), writer.as_fd());
    drop(writer);
    session.own().0.flush().expect("the compositor listens");
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).expect("the app writes");
    bytes
}

fn a_dragged_wayland_window_content_reaches_another_program() -> Result<(), String> {
    use wl_data_device_manager::DndAction as Action;
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("zwlr_screencopy_manager_v1", 1),
        ("wl_data_device_manager", 3),
    ];
    let session = Wayland::start("drag-real", &needs)?;
    let mut place = Place::show(&session);
    let cases: [(&str, &str, &[u8], Option<&str>); 5] = [
        (
            "text",
            "text/plain;charset=utf-8",
            b"seven \xc2\xa77",
            Some("did Copy"),
        ),
        (
            "links",
            "text/uri-list",
            b"https://example.org/\r\n",
            Some("did Copy"),
        ),
        (
            "files",
            "text/uri-list",
            b"file:///a%20b\r\n",
            Some("did Move"),
        ),
        (
            "bytes",
            "application/x-smudge-check",
            &[0, 255, 1],
            Some("did Copy"),
        ),
        ("text", "", b"", None),
    ];
    for (content, kind, wanted, did) in cases {
        let mut command = session.client(&this("drags-alone"));
        command.env(CONTENT, content);
        let client = Client::start(command);
        let red = |pixel: [u8; 3]| pixel == RED;
        let source = wait_for(|| session.pictures()[0].bounds(red));
        let [left, top, _, _] = source.expect("the window shows");
        let (x, y) = (left + 5, top + 5);
        let to = (1280 - SIDE / 2, SIDE / 2);
        place.taker.wants = did.map(|did| match did {
            "did Move" => Action::Move,
            _ => Action::Copy,
        });
        place.taker.dropped = None;
        session.point(x, y);
        session.press(true);
        session.point(x + 10, y);
        session.point(x + 25, y);
        assert_eq!(
            client.until(|line| line == "begins").1.as_deref(),
            Some("begins")
        );
        let entered = wait_for(|| {
            session.point(to.0, to.1);
            session.point(to.0 + 1, to.1);
            place.catch_up(&session);
            place.taker.over.is_some().then_some(())
        });
        assert!(
            entered.is_some(),
            "{content}: the drag does not leave the app"
        );
        place.catch_up(&session);
        session.press(false);
        let Some(did) = did else {
            assert_says(&client, &["end false"]);
            assert!(place.taker.dropped.is_none());
            assert!(client.finish());
            continue;
        };
        place.wait(&session, "nothing falls", |taker| taker.dropped.is_some());
        let offer = place.taker.dropped.take().expect("it fell");
        assert!(place.taker.types.iter().any(|one| one == kind));
        assert_eq!(read(&session, &offer, kind), wanted, "{content}");
        offer.finish();
        offer.destroy();
        place.catch_up(&session);
        assert_says(&client, &[did, "end true"]);
        session.click(x, y);
        assert_says(&client, &["clicked"]);
        assert!(client.finish());
        let gone = wait_for(|| session.pictures()[0].bounds(red).is_none().then_some(()));
        assert!(gone.is_some(), "the window stays");
    }
    Ok(())
}

/// A place where the app takes its own drags, which says so.
fn target(name: &'static str) -> Element<Panel> {
    let zone = panel().width(pct(100.0)).height(px(100.0));
    let zone = zone.on_file_hover(|_| println!("files of the app itself"));
    zone.drop_target(
        |_: &u32| true,
        move |number, at| println!("{name} gets {number} at {} {}", at.x, at.y),
    )
}

/// Something red that a person can drag, whose content `kind` names.
fn source(kind: String) -> Element<Panel> {
    let actions = match kind.as_str() {
        "link" => DragActions::LINK,
        _ => DragActions::COPY | DragActions::MOVE | DragActions::LINK,
    };
    let content = move || {
        println!("begins");
        match kind.as_str() {
            "links" => DragPayload::Uris(vec!["https://example.org/".into()]),
            "files" => DragPayload::Files(vec!["/a b".into()]),
            "bytes" => DragPayload::Custom("application/x-smudge-check".into(), vec![0, 255, 1]),
            _ => DragPayload::Text("seven \u{a7}7".into()),
        }
    };
    let preview = || panel().width(px(12.0)).height(px(8.0));
    panel()
        .width(px(40.0))
        .height(px(40.0))
        .background(Color::rgb(255, 0, 0))
        .on_press(|| println!("clicked"))
        .drag_source(|| 7_u32)
        .drag_preview(move || preview().background(Color::rgb(200, 30, 30)))
        .drag_out(content, actions)
        .on_drag_action(|action| println!("did {action:?}"))
        .on_drag_miss(|_| println!("miss"))
        .on_drag_end(|took| println!("end {took}"))
}

/// Runs as the client `name`, if it is the one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let is_alone = name == "drags-alone";
    if name != "drags" && !is_alone {
        return None;
    }
    let kind = std::env::var(CONTENT).expect("what to drag");
    let attributes = || WindowAttributes::new().size(Size::new(200.0, 160.0));
    Some(exit(run_with(
        attributes(),
        move || {
            assert!(window::supports(Capability::DragOut));
            let is_x11 = std::env::var_os("WAYLAND_DISPLAY").is_none();
            assert_eq!(window::supports(Capability::DragLink), is_x11);
            if !is_alone {
                window::open(attributes(), || target("second"));
            }
            panel().column().child(source(kind)).child(target("first"))
        },
        |_| listen_for(|_| false),
    )))
}
