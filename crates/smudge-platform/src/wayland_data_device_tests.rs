//! Headless tests for Wayland file drag events and URI lists.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use smudge_core::dropped_file::DroppedFile;
use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::SurfaceId;
use smudge_test::Harness;
use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_keyboard, wl_pointer,
    wl_registry, wl_seat, wl_surface, wl_touch,
};
use wayland_client::{ConnectError, Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::{
    CopyText, DragOffer, DragState, OfferTypes, PasteRequest, PendingCopy, PendingSource,
    READ_LIMIT, READ_POLL, Seat, State, paths_from_uri_list,
};

fn simulate_drag(files: bool) -> Option<impl FnMut(wl_data_device::Event) -> Vec<InputEvent>> {
    // A closed peer gives the inert proxies a backend without a compositor.
    let (socket, peer) = UnixStream::pair().expect("a local socket pair");
    drop(peer);
    let conn = match Connection::from_socket(socket) {
        Ok(conn) => conn,
        Err(ConnectError::NoWaylandLib) => {
            eprintln!("skipped: the Wayland client library is unavailable");
            return None;
        }
        Err(error) => panic!("cannot create the inert Wayland backend: {error}"),
    };
    let queue = conn.new_event_queue::<State>();
    let backend = conn.backend().downgrade();
    let device = wl_data_device::WlDataDevice::inert(backend.clone());
    let mut state = State::default();
    let mut seat = super::Seat::new(
        wayland_client::protocol::wl_seat::WlSeat::inert(backend.clone()),
        device.clone(),
    );
    seat.drag = DragState {
        offer: Some(DragOffer {
            offer: wl_data_offer::WlDataOffer::inert(backend),
            serial: 1,
            files,
            paths: super::DragPaths::Unknown,
        }),
        ..DragState::default()
    };
    state.seats.insert(7, seat);
    Some(move |event| {
        State::event(&mut state, &device, event, &7, &conn, &queue.handle());
        state.dispatch_drags(|_| (None, false));
        let events = heard(&state);
        state.events.clear();
        events
    })
}

/// Returns the events the surfaces are about to hear, whichever is to.
fn heard(state: &State) -> Vec<InputEvent> {
    state
        .events
        .iter()
        .map(|(_, event)| event.clone())
        .collect()
}

#[test]
fn file_drag_motion_moves_hover_between_zones_until_leave() {
    let Some(mut dispatch) = simulate_drag(true) else {
        return;
    };
    let heard = Rc::new(RefCell::new(Vec::new()));
    let mut harness = Harness::new(120.0, 80.0, 1.0, {
        let heard = heard.clone();
        move || {
            let zone = |name| {
                panel().width(px(40.0)).height(px(30.0)).on_file_hover({
                    let heard = heard.clone();
                    move |paths| {
                        heard
                            .borrow_mut()
                            .push((name, paths.map(native_file_paths)))
                    }
                })
            };
            panel().child(zone("left")).child(zone("right"))
        }
    });
    harness.frame();
    // The fixture starts after a file offer was accepted at entry.
    harness.hover_files(Vec::new(), Point { x: 10.0, y: 10.0 });

    let motion = || wl_data_device::Event::Motion {
        time: 2,
        x: 50.25,
        y: 10.5,
    };
    let events = dispatch(motion());
    assert!(
        matches!(
            events.as_slice(),
            [InputEvent::FileHovered { files: paths, position }]
                if paths.is_empty() && *position == Point { x: 50.25, y: 10.5 }
        ),
        "unexpected motion events: {events:?}"
    );
    for event in events {
        harness.event(event);
    }
    assert_eq!(
        heard.borrow().as_slice(),
        [
            ("left", Some(Vec::new())),
            ("left", None),
            ("right", Some(Vec::new()))
        ]
    );

    for event in dispatch(wl_data_device::Event::Leave) {
        harness.event(event);
    }
    assert_eq!(
        heard.borrow().as_slice(),
        [
            ("left", Some(Vec::new())),
            ("left", None),
            ("right", Some(Vec::new())),
            ("right", None)
        ]
    );
    assert!(
        dispatch(motion()).is_empty(),
        "motion after leave must not restart hover"
    );
}

#[test]
fn non_file_drag_motion_does_not_report_file_hover() {
    let Some(mut dispatch) = simulate_drag(false) else {
        return;
    };
    let events = dispatch(wl_data_device::Event::Motion {
        time: 2,
        x: 50.25,
        y: 10.5,
    });
    assert!(events.is_empty(), "unexpected motion events: {events:?}");
}

#[test]
fn a_plain_list_yields_the_paths_of_its_file_uris() {
    let list = b"file:///tmp/a.txt\r\nfile:///home/user/b c.txt\r\n";

    assert_eq!(
        paths_from_uri_list(list),
        ["/tmp/a.txt", "/home/user/b c.txt"].map(PathBuf::from)
    );
}

#[test]
fn percent_escapes_decode_into_the_paths_they_name() {
    let list = b"file:///home/user/My%20File.txt\r\nfile:///home/user/%C3%A9.txt\r\n";

    assert_eq!(
        paths_from_uri_list(list),
        ["/home/user/My File.txt", "/home/user/é.txt"].map(PathBuf::from)
    );
}

#[test]
fn percent_escapes_preserve_non_utf8_path_bytes() {
    let paths = paths_from_uri_list(b"file:///tmp/%FF\r\n");

    let [path] = paths.as_slice() else {
        panic!("expected one path, got {paths:?}");
    };
    assert_eq!(path.as_os_str().as_bytes(), b"/tmp/\xFF");
}

#[test]
fn raw_non_utf8_path_bytes_are_preserved() {
    let paths = paths_from_uri_list(b"file:///tmp/\xFF\r\n");

    let [path] = paths.as_slice() else {
        panic!("expected one path, got {paths:?}");
    };
    assert_eq!(path.as_os_str().as_bytes(), b"/tmp/\xFF");
}

#[test]
fn paths_with_nul_are_skipped_without_discarding_other_paths() {
    let list = b"file:///tmp/%00.txt\r\nfile:///tmp/a\0b\r\nfile:///tmp/ok\r\n";

    assert_eq!(paths_from_uri_list(list), [PathBuf::from("/tmp/ok")]);
}

#[test]
fn a_localhost_host_names_a_file_of_this_machine() {
    let list = b"file://localhost/tmp/a.txt\r\n";

    assert_eq!(paths_from_uri_list(list), [PathBuf::from("/tmp/a.txt")]);
}

#[test]
fn lines_that_are_no_local_file_yield_nothing() {
    let list = concat!(
        "# a comment\r\n",
        "\r\n",
        "https://smudge.rs/index.html\r\n",
        "file://otherhost/tmp/a.txt\r\n",
        "not a uri at all\r\n",
    );

    assert_eq!(paths_from_uri_list(list.as_bytes()), Vec::<PathBuf>::new());
}

#[test]
fn an_authority_that_only_starts_like_localhost_yields_nothing() {
    for uri in [
        "file://localhost:8080/tmp/a.txt",
        "file://localhostfoo/tmp/a.txt",
        "file://localhost",
    ] {
        assert!(paths_from_uri_list(uri.as_bytes()).is_empty(), "{uri}");
    }
}

/// Runs the production poll over a private pipe without a display.
fn read_test_pipe(pipe: std::io::PipeReader) -> Option<Vec<PathBuf>> {
    let (mut transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    transfers
        .read(pipe, Some(Instant::now() + super::READ_TIMEOUT))
        .expect("read request");
    while !reader
        .poll(None, false, Some(READ_POLL))
        .expect("poll pipe")
        .transfers
    {}
    transfers
        .take_ready()
        .0
        .pop()
        .expect("read completed")
        .paths
}

#[test]
fn a_pipe_that_ends_yields_what_it_carried() {
    let (reader, mut writer) = std::io::pipe().expect("a pipe");
    let sender = std::thread::spawn(move || writer.write_all(b"file:///tmp/a.txt\r\n").is_ok());
    let received = read_test_pipe(reader);
    assert!(sender.join().expect("the sender"));
    assert_eq!(received, Some(vec![PathBuf::from("/tmp/a.txt")]));
}

#[test]
fn a_pipe_over_the_limit_yields_nothing() {
    let (reader, mut writer) = std::io::pipe().expect("a pipe");
    let payload = vec![b'x'; READ_LIMIT + 1];
    let sender = std::thread::spawn(move || {
        let _ = writer.write_all(&payload);
    });
    let received = read_test_pipe(reader);
    sender.join().expect("the sender");
    assert_eq!(received, None);
}

#[test]
fn an_escape_that_is_not_one_stays_as_it_is() {
    let list = b"file:///tmp/100%.txt\r\n";

    assert_eq!(paths_from_uri_list(list), [PathBuf::from("/tmp/100%.txt")]);
}

/// A disconnected socket gives tests inert protocol objects, never a display.
fn inert_seats() -> Option<(Connection, State)> {
    let (socket, peer) = UnixStream::pair().expect("a local socket pair");
    drop(peer);
    let conn = match Connection::from_socket(socket) {
        Ok(conn) => conn,
        Err(ConnectError::NoWaylandLib) => {
            eprintln!("skipped: the Wayland client library is unavailable");
            return None;
        }
        Err(error) => panic!("cannot create the inert Wayland backend: {error}"),
    };
    let mut state = State::default();
    for name in [7, 8] {
        let backend = conn.backend().downgrade();
        let mut seat = Seat::new(
            wl_seat::WlSeat::inert(backend.clone()),
            wl_data_device::WlDataDevice::inert(backend.clone()),
        );
        seat.keyboard = Some(wl_keyboard::WlKeyboard::inert(backend.clone()));
        seat.pointer = Some(wl_pointer::WlPointer::inert(backend.clone()));
        seat.touch = Some(wl_touch::WlTouch::inert(backend));
        state.seats.insert(name, seat);
    }
    Some((conn, state))
}

#[test]
fn serials_follow_input_dispatch_order_and_stay_on_the_keyboard_seat() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let queue = conn.new_event_queue::<State>().handle();
    let backend = conn.backend().downgrade();
    let keyboard = wl_keyboard::WlKeyboard::inert(backend.clone());
    let pointer = wl_pointer::WlPointer::inert(backend.clone());
    let touch = wl_touch::WlTouch::inert(backend.clone());
    let surface = wl_surface::WlSurface::inert(backend);
    let enter = |state: &mut State, seat, serial| {
        State::event(
            state,
            &keyboard,
            wl_keyboard::Event::Enter {
                serial,
                surface: surface.clone(),
                keys: Vec::new(),
            },
            &seat,
            &conn,
            &queue,
        )
    };
    enter(&mut state, 8, 4);
    enter(&mut state, 7, u32::MAX);
    State::event(
        &mut state,
        &pointer,
        wl_pointer::Event::Button {
            serial: 0,
            time: 0,
            button: 272,
            state: WEnum::Value(wl_pointer::ButtonState::Pressed),
        },
        &7,
        &conn,
        &queue,
    );
    assert_eq!(state.focused_seat().and_then(|seat| seat.serial), Some(0));
    State::event(
        &mut state,
        &touch,
        wl_touch::Event::Down {
            serial: 1,
            time: 0,
            surface: surface.clone(),
            id: 1,
            x: 0.0,
            y: 0.0,
        },
        &7,
        &conn,
        &queue,
    );
    assert_eq!(state.focused_seat().and_then(|seat| seat.serial), Some(1));
    State::event(
        &mut state,
        &pointer,
        wl_pointer::Event::Button {
            serial: 2,
            time: 0,
            button: 272,
            state: WEnum::Value(wl_pointer::ButtonState::Pressed),
        },
        &8,
        &conn,
        &queue,
    );
    assert_eq!(
        state.keyboard_seat,
        Some(7),
        "pointer must not choose another seat"
    );
    assert_eq!(state.focused_seat().and_then(|seat| seat.serial), Some(1));
    State::event(
        &mut state,
        &keyboard,
        wl_keyboard::Event::Key {
            serial: 3,
            time: 0,
            key: 30,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
        },
        &8,
        &conn,
        &queue,
    );
    assert_eq!(state.keyboard_seat, Some(8));
    assert_eq!(state.focused_seat().and_then(|seat| seat.serial), Some(3));
}

#[test]
fn only_a_secret_is_offered_with_the_mark_that_histories_respect() {
    let mark = b"x-kde-passwordManagerHint";
    for secret in [true, false] {
        let Some((_, mut state)) = inert_seats() else {
            return;
        };
        let (socket, mut compositor) = UnixStream::pair().expect("a local socket pair");
        let conn = Connection::from_socket(socket).expect("the library is there");
        let queue = conn.new_event_queue::<State>().handle();
        let registry = conn.display().get_registry(&queue, ());
        let manager = registry.bind(1, 3, &queue, ());
        let seat = registry.bind::<wl_seat::WlSeat, _, _>(2, 1, &queue, 7);
        let device = wl_data_device_manager::WlDataDeviceManager::get_data_device(
            &manager, &seat, &queue, 7,
        );
        state.manager = Some(manager);
        state.keyboard_seat = Some(7);
        let seat = state.seats.get_mut(&7).expect("seat");
        seat.device = device;
        seat.focused = true;
        seat.serial = Some(1);
        let copy = state.begin_copy(Arc::from("hunter2"), secret, &queue);
        let copy = copy.expect("a focused seat takes a copy");
        conn.flush().expect("the compositor reads");
        let mut told = [0; 4096];
        let length = compositor.read(&mut told).expect("the requests arrive");
        let marked = told[..length].windows(mark.len()).any(|part| part == mark);
        assert_eq!(marked, secret);

        let (reader, writer) = std::io::pipe().expect("private send pipe");
        let data = state.seats[&7]
            .pending
            .as_ref()
            .expect("a copy")
            .data
            .clone();
        State::event(
            &mut state,
            &copy.source,
            wl_data_source::Event::Send {
                mime_type: String::from("x-kde-passwordManagerHint"),
                fd: writer.into(),
            },
            &data,
            &conn,
            &queue,
        );
        let held = crate::clipboard::read_to_end_with(
            reader,
            Duration::from_secs(1),
            32,
            None::<fn() -> bool>,
        );
        assert_eq!(held.as_deref(), Some(b"secret".as_slice()));
    }
}

#[test]
fn copy_refuses_a_lost_focus_even_when_another_seat_keeps_focus() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let queue = conn.new_event_queue::<State>().handle();
    let backend = conn.backend().downgrade();
    let keyboard = wl_keyboard::WlKeyboard::inert(backend.clone());
    let surface = wl_surface::WlSurface::inert(backend.clone());
    state.manager = Some(wl_data_device_manager::WlDataDeviceManager::inert(backend));
    for name in [8, 7] {
        State::event(
            &mut state,
            &keyboard,
            wl_keyboard::Event::Enter {
                serial: name,
                surface: surface.clone(),
                keys: Vec::new(),
            },
            &name,
            &conn,
            &queue,
        );
    }
    State::event(
        &mut state,
        &keyboard,
        wl_keyboard::Event::Leave { serial: 9, surface },
        &7,
        &conn,
        &queue,
    );
    assert!(
        state
            .begin_copy(Arc::from("not copied"), false, &queue)
            .is_none()
    );
    assert!(state.seats[&8].focused);
    assert_eq!(state.seats[&7].serial, None);
    assert!(state.seats.values().all(|seat| seat.source.is_none()));
}

#[test]
fn owned_text_is_pasted_directly_even_when_the_offer_cannot_be_read() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let backend = conn.backend().downgrade();
    let seat = state.seats.get_mut(&7).expect("first seat");
    seat.selection = Some(wl_data_offer::WlDataOffer::inert(backend.clone()));
    seat.source = Some((
        wl_data_source::WlDataSource::inert(backend),
        Arc::from("owned text"),
    ));
    assert!(matches!(
        seat.paste_request(),
        Some(PasteRequest::Local("owned text"))
    ));
}

#[test]
fn selection_replacement_retires_only_that_seats_previous_offer() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let backend = conn.backend().downgrade();
    let mut retired = 0;
    let mut retire = |_| retired += 1;
    for name in [7, 8, 7] {
        state.selection(
            name,
            Some(wl_data_offer::WlDataOffer::inert(backend.clone())),
            None,
            &mut retire,
        );
    }
    state.selection(7, None, None, &mut retire);
    state.selection(7, None, None, &mut retire);
    state.selection(
        5,
        Some(wl_data_offer::WlDataOffer::inert(backend)),
        None,
        retire,
    );
    assert_eq!(
        retired, 3,
        "retire the old, replacement, and orphaned offers"
    );
    assert!(state.seats[&8].selection.is_some());
}

#[test]
fn copy_paste_pipe_can_service_a_source_while_it_waits() {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    let mut writer = Some(writer);
    let mut calls = 0;
    let received = crate::clipboard::read_to_end_with(
        reader,
        Duration::from_secs(1),
        32,
        Some(|| {
            calls += 1;
            if calls == 2
                && let Some(mut writer) = writer.take()
            {
                writer
                    .write_all(b"another seat")
                    .expect("write short text to the pipe");
            }
            true
        }),
    );
    assert_eq!(received.as_deref(), Some(b"another seat".as_slice()));
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[test]
fn compositor_rejection_keeps_the_old_source_and_reports_failed_cut() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let queue = conn.new_event_queue::<State>().handle();
    let registry = conn.display().get_registry(&queue, ());
    let manager: wl_data_device_manager::WlDataDeviceManager = registry.bind(1, 3, &queue, ());
    let old_data = CopyText::new(7, Arc::from("old clipboard"));
    let old = manager.create_data_source(&queue, old_data.clone());
    let new_data = CopyText::new(7, Arc::from("selected text"));
    let new = manager.create_data_source(&queue, new_data.clone());
    assert_ne!(old.id(), new.id());
    let seat = state.seats.get_mut(&7).expect("seat");
    seat.focused = true;
    seat.source = Some((old.clone(), old_data.text));
    let barrier = Arc::new(AtomicBool::new(true));
    seat.pending = Some(PendingSource {
        source: new.clone(),
        data: new_data.clone(),
        observed: false,
        barrier: Arc::clone(&barrier),
    });
    let pending = PendingCopy {
        name: 7,
        source: new.clone(),
        barrier,
    };
    State::event(
        &mut state,
        &new,
        wl_data_source::Event::Cancelled,
        &new_data,
        &conn,
        &queue,
    );
    assert!(!state.finish_copy(pending, true));
    assert!(old.is_alive());
    assert!(matches!(
        state.seats[&7].paste_request(),
        Some(PasteRequest::Local("old clipboard"))
    ));
}

#[test]
fn selection_must_echo_this_copy_not_an_unrelated_offer() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let queue = conn.new_event_queue::<State>().handle();
    let registry = conn.display().get_registry(&queue, ());
    let manager: wl_data_device_manager::WlDataDeviceManager = registry.bind(1, 3, &queue, ());
    let copy_text: Arc<str> = Arc::from("clipboard");
    let unrelated = CopyText::new(7, Arc::clone(&copy_text)).tag;
    for (sync, offer, matching, leave, success) in [
        (true, false, false, false, false),
        (true, true, false, false, false),
        (false, true, true, false, false),
        (true, true, true, true, true),
    ] {
        let data = CopyText::new(7, Arc::clone(&copy_text));
        assert_ne!(data.tag, unrelated);
        let tag = data.tag.clone();
        let source = manager.create_data_source(&queue, data.clone());
        let seat = state.seats.get_mut(&7).expect("seat");
        seat.focused = true;
        let barrier = Arc::new(AtomicBool::new(sync));
        seat.pending = Some(PendingSource {
            source: source.clone(),
            data,
            observed: false,
            barrier: Arc::clone(&barrier),
        });
        let pending = PendingCopy {
            name: 7,
            source: source.clone(),
            barrier,
        };
        if offer {
            let types = OfferTypes::default();
            types.advertise("text/plain".into());
            types.advertise(if matching { tag } else { unrelated.clone() });
            let tag = types.tag().expect("recognized ownership tag");
            assert_eq!(types.text.get().as_deref(), Some("text/plain"));
            state.selection(
                7,
                Some(wl_data_offer::WlDataOffer::inert(
                    conn.backend().downgrade(),
                )),
                Some(&tag),
                |offer| offer.destroy(),
            );
        }
        if leave {
            state.seats.get_mut(&7).expect("seat").lose_focus();
        }
        assert_eq!(state.finish_copy(pending, sync), success);
        assert_eq!(
            source.is_alive(),
            matching,
            "keep an observed source even after Leave or sync timeout"
        );
    }
    assert!(matches!(
        state.seats[&7].paste_request(),
        Some(PasteRequest::Local("clipboard"))
    ));
}

#[test]
fn losing_focus_before_an_unseen_acceptance_keeps_the_source_without_cutting() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let queue = conn.new_event_queue::<State>().handle();
    let registry = conn.display().get_registry(&queue, ());
    let manager: wl_data_device_manager::WlDataDeviceManager = registry.bind(1, 3, &queue, ());
    state.manager = Some(manager.clone());
    state.keyboard_seat = Some(7);
    let data = CopyText::new(7, Arc::from("selected text"));
    let source = manager.create_data_source(&queue, data.clone());
    let seat = state.seats.get_mut(&7).expect("seat");
    seat.focused = true;
    seat.lose_focus();
    let barrier = Arc::new(AtomicBool::new(true));
    seat.pending = Some(PendingSource {
        source: source.clone(),
        data: data.clone(),
        observed: false,
        barrier: Arc::clone(&barrier),
    });
    let copy = PendingCopy {
        name: 7,
        source: source.clone(),
        barrier,
    };
    assert!(!state.finish_copy(copy, true), "no echo means no Cut");
    assert!(
        source.is_alive(),
        "Weston may have handed this source to the next focused app"
    );
    assert!(!matches!(
        state.seats[&7].paste_request(),
        Some(PasteRequest::Local(_))
    ));

    let (reader, writer) = std::io::pipe().expect("private send pipe");
    State::event(
        &mut state,
        &source,
        wl_data_source::Event::Send {
            mime_type: "text/plain".into(),
            fd: writer.into(),
        },
        &data,
        &conn,
        &queue,
    );
    let received = crate::clipboard::read_to_end_with(
        reader,
        Duration::from_secs(1),
        32,
        None::<fn() -> bool>,
    );
    assert_eq!(received.as_deref(), Some(b"selected text".as_slice()));

    state.selection(
        7,
        Some(wl_data_offer::WlDataOffer::inert(
            conn.backend().downgrade(),
        )),
        Some(&data.tag),
        |offer| offer.destroy(),
    );
    state.seats.get_mut(&7).expect("seat").focused = true;
    state.settle_copies();
    assert!(matches!(
        state.seats[&7].paste_request(),
        Some(PasteRequest::Local("selected text"))
    ));
}

#[test]
fn an_unsynced_attempt_is_bounded_until_a_focused_barrier_resolves_it() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let queue = conn.new_event_queue::<State>().handle();
    let registry = conn.display().get_registry(&queue, ());
    let manager: wl_data_device_manager::WlDataDeviceManager = registry.bind(1, 3, &queue, ());
    let data = CopyText::new(7, Arc::from("first copy"));
    let source = manager.create_data_source(&queue, data.clone());
    state.manager = Some(manager);
    state.keyboard_seat = Some(7);
    let seat = state.seats.get_mut(&7).expect("seat");
    seat.focused = true;
    seat.serial = Some(1);
    let barrier = Arc::new(AtomicBool::new(false));
    seat.pending = Some(PendingSource {
        source: source.clone(),
        data,
        observed: false,
        barrier: Arc::clone(&barrier),
    });
    let copy = PendingCopy {
        name: 7,
        source: source.clone(),
        barrier: Arc::clone(&barrier),
    };
    assert!(!state.finish_copy(copy, false));
    assert!(source.is_alive());
    assert!(
        state
            .begin_copy(Arc::from("second copy"), false, &queue)
            .is_none()
    );
    barrier.store(true, Ordering::Relaxed);
    state.settle_copies();
    assert!(
        !source.is_alive(),
        "a focused complete sync without echo retires the one pending source"
    );
    assert!(state.seats[&7].pending.is_none());
}

#[test]
fn leaving_a_second_seat_restores_the_first_stationary_hover() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    for name in [7, 8] {
        let seat = state.seats.get_mut(&name).expect("seat");
        seat.drag.offer = Some(DragOffer {
            offer: wl_data_offer::WlDataOffer::inert(conn.backend().downgrade()),
            serial: name,
            files: true,
            paths: super::DragPaths::Unknown,
        });
        state.drags.push((
            name,
            wl_data_device::Event::Motion {
                time: 0,
                x: f64::from(name),
                y: 1.0,
            },
        ));
    }
    state.dispatch_drags(|_| (None, false));
    assert_eq!(state.hover_seat, Some(8));
    state.events.clear();
    state.drags.push((8, wl_data_device::Event::Leave));
    state.dispatch_drags(|_| (None, false));
    assert_eq!(state.hover_seat, Some(7));
    assert!(matches!(
        heard(&state).as_slice(),
        [InputEvent::FileHoverCancelled, InputEvent::FileHovered { position, .. }]
            if *position == Point { x: 7.0, y: 1.0 }
    ));
}

#[test]
fn a_drop_on_an_inactive_seat_republishes_the_current_hover() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let seat = state.seats.get_mut(&8).expect("seat");
    seat.drag.offer = Some(DragOffer {
        offer: wl_data_offer::WlDataOffer::inert(conn.backend().downgrade()),
        serial: 8,
        files: true,
        paths: super::DragPaths::Unknown,
    });
    seat.drag.position = Point { x: 30.0, y: 20.0 };
    state.hover_seat = Some(8);
    state.hover_order = vec![7, 8];
    state.publish_drag_events(
        7,
        None,
        vec![InputEvent::FileDropped {
            files: vec![DroppedFile::from_path("/file")],
            position: Point::default(),
        }],
    );
    assert_eq!(state.hover_seat, Some(8));
    assert!(matches!(
        heard(&state).as_slice(),
        [InputEvent::FileDropped { .. }, InputEvent::FileHovered { position, .. }]
            if *position == Point { x: 30.0, y: 20.0 }
    ));
}

#[test]
fn a_refocus_enter_cannot_settle_before_its_selection_arrives() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let queue = conn.new_event_queue::<State>().handle();
    let registry = conn.display().get_registry(&queue, ());
    let manager: wl_data_device_manager::WlDataDeviceManager = registry.bind(1, 3, &queue, ());
    for matching in [false, true] {
        let data = CopyText::new(7, Arc::from("hidden successful copy"));
        let source = manager.create_data_source(&queue, data.clone());
        let old_barrier = Arc::new(AtomicBool::new(true));
        let seat = state.seats.get_mut(&7).expect("seat");
        seat.lose_focus();
        seat.pending = Some(PendingSource {
            source: source.clone(),
            data: data.clone(),
            observed: false,
            barrier: Arc::clone(&old_barrier),
        });
        let keyboard = seat.keyboard.as_ref().expect("keyboard").clone();
        let surface = wl_surface::WlSurface::inert(conn.backend().downgrade());
        State::event(
            &mut state,
            &keyboard,
            wl_keyboard::Event::Enter {
                serial: 20,
                surface,
                keys: Vec::new(),
            },
            &7,
            &conn,
            &queue,
        );
        state.settle_copies();
        assert!(
            source.is_alive(),
            "Enter alone cannot confirm or retire the hidden source"
        );
        let seat = &state.seats[&7];
        let new_barrier = Arc::clone(&seat.pending.as_ref().expect("still pending").barrier);
        assert!(!Arc::ptr_eq(&new_barrier, &old_barrier));
        assert!(!new_barrier.load(Ordering::Relaxed));
        if matching {
            state.selection(
                7,
                Some(wl_data_offer::WlDataOffer::inert(
                    conn.backend().downgrade(),
                )),
                Some(&data.tag),
                |offer| offer.destroy(),
            );
        }
        new_barrier.store(true, Ordering::Relaxed);
        state.settle_copies();
        assert_eq!(source.is_alive(), matching);
        assert!(state.seats[&7].pending.is_none());
    }
}

/// Starts a real drag state with an inert offer and a synthetic transfer pipe.
fn start_hover(
    state: &mut State,
    conn: &Connection,
    wants_paths: bool,
    writer: &mut Option<std::io::PipeWriter>,
) {
    let seat = state.seats.get_mut(&7).expect("seat");
    let over = Some(*seat.drag.surface.get_or_insert_with(surface));
    let mut events = Vec::new();
    seat.drag.enter(
        DragOffer {
            offer: wl_data_offer::WlDataOffer::inert(conn.backend().downgrade()),
            serial: 6,
            files: true,
            paths: super::DragPaths::Unknown,
        },
        wants_paths,
        state.transfers.as_mut(),
        &mut |link, _, deadline| {
            assert!(writer.is_none(), "the hover may start only once");
            let (pipe, send) = std::io::pipe().expect("synthetic URI pipe");
            *writer = Some(send);
            link.read(pipe, deadline)
        },
        &mut events,
    );
    state.publish_drag_events(7, over, events);
}

fn pump_drag_result(reader: &mut super::Reader) {
    for _ in 0..8 {
        if reader
            .poll(None, false, Some(READ_POLL))
            .expect("poll private pipe")
            .transfers
        {
            return;
        }
    }
    panic!("the file list never completed");
}

fn write_short_uri(mut writer: std::io::PipeWriter) {
    writer
        .write_all(b"file:///example.txt\r\n")
        .expect("synthetic URI");
}

#[test]
fn completed_prefetch_reaches_the_hover_and_is_reused_at_drop() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let mut writer = None;
    start_hover(&mut state, &conn, true, &mut writer);
    assert!(
        matches!(heard(&state).as_slice(), [InputEvent::FileHovered { files: paths, .. }] if paths.is_empty())
    );
    state.events.clear();
    state.drags.push((
        7,
        wl_data_device::Event::Motion {
            time: 0,
            x: 25.0,
            y: 5.0,
        },
    ));
    state.dispatch_drags(|_| (None, true));
    state.events.clear();
    write_short_uri(writer.take().expect("prefetch started"));
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(
        matches!(heard(&state).as_slice(), [InputEvent::FileHovered { files: paths, position }]
        if native_file_paths(paths) == [PathBuf::from("/example.txt")] && *position == Point { x: 25.0, y: 5.0 })
    );
    state.events.clear();
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drag_events(
        |_| (None, true),
        |_, _, _| panic!("already read during hover"),
    );
    assert!(
        matches!(heard(&state).as_slice(), [InputEvent::FileDropped { files: paths, position }]
        if native_file_paths(paths) == [PathBuf::from("/example.txt")] && *position == Point { x: 25.0, y: 5.0 })
    );
}

#[test]
fn without_a_listener_the_first_receive_is_deferred_to_drop() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let mut writer = None;
    start_hover(&mut state, &conn, false, &mut writer);
    assert!(writer.is_none());
    state.events.clear();
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drag_events(
        |_| (None, false),
        |link, _, deadline| {
            let (pipe, send) = std::io::pipe().expect("synthetic URI pipe");
            writer = Some(send);
            link.read(pipe, deadline)
        },
    );
    assert!(
        state.events.is_empty(),
        "drop cannot wait for a stalled writer on the window thread"
    );
    write_short_uri(writer.expect("the drop starts the read"));
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(
        matches!(heard(&state).as_slice(), [InputEvent::FileDropped { files: paths, .. }]
        if native_file_paths(paths) == [PathBuf::from("/example.txt")])
    );
}

#[test]
fn drop_waits_off_thread_for_the_same_incomplete_hover_receive() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let mut writer = None;
    start_hover(&mut state, &conn, true, &mut writer);
    state.events.clear();
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drag_events(
        |_| (None, true),
        |_, _, _| panic!("drop must not reissue an in-flight read"),
    );
    assert_eq!(state.drops.len(), 1);
    assert!(state.events.is_empty());
    write_short_uri(writer.expect("prefetch writer"));
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(
        matches!(heard(&state).as_slice(), [InputEvent::FileDropped { files: paths, .. }]
        if native_file_paths(paths) == [PathBuf::from("/example.txt")])
    );
    assert!(state.drops.is_empty());
}

#[test]
fn late_completed_hover_does_not_resume_after_leave() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let mut writer = None;
    start_hover(&mut state, &conn, true, &mut writer);
    state.events.clear();
    write_short_uri(writer.expect("prefetch writer"));
    pump_drag_result(&mut reader);
    state.drags.push((7, wl_data_device::Event::Leave));
    state.dispatch_drags(|_| (None, true));
    state.finish_transfers();
    assert!(matches!(
        heard(&state).as_slice(),
        [InputEvent::FileHoverCancelled]
    ));
}

#[test]
fn a_stalled_source_times_out_and_cancels_the_pending_drop() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let mut writer = None;
    start_hover(&mut state, &conn, true, &mut writer);
    state.events.clear();
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drag_events(
        |_| (None, true),
        |_, _, _| panic!("do not restart the existing read"),
    );
    let _stalled = writer.expect("keep writer open without writing");
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(matches!(
        heard(&state).as_slice(),
        [InputEvent::FileHoverCancelled]
    ));
    assert!(state.drops.is_empty());
}

#[test]
fn a_closed_reader_does_not_leave_a_drop_pending() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let mut writer = None;
    start_hover(&mut state, &conn, true, &mut writer);
    state.events.clear();
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drag_events(
        |_| (None, true),
        |_, _, _| panic!("drop must reuse the pending read"),
    );
    assert_eq!(state.drops.len(), 1);
    drop(reader);
    state.finish_transfers();
    assert!(matches!(
        heard(&state).as_slice(),
        [InputEvent::FileHoverCancelled]
    ));
    assert!(state.drops.is_empty());
}

#[test]
fn drag_pipe_and_display_readiness_share_the_same_poll() {
    use std::os::fd::AsFd as _;

    let (display, mut display_peer) = UnixStream::pair().expect("synthetic display socket");
    display_peer.write_all(b"event").expect("display readiness");
    let (mut transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    let (pipe, writer) = std::io::pipe().expect("synthetic URI pipe");
    let id = transfers
        .read(pipe, Some(Instant::now() + super::READ_TIMEOUT))
        .expect("begin receive");
    write_short_uri(writer);
    let initial = reader
        .poll(Some(display.as_fd()), false, Some(READ_POLL))
        .expect("poll both");
    assert!(initial.display);
    pump_drag_result(&mut reader);
    let (result, alive) = transfers.take_ready();
    assert!(alive);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].id, id);
    assert_eq!(result[0].paths, Some(vec![PathBuf::from("/example.txt")]));
}

#[test]
fn hovering_past_the_drop_budget_does_not_expire_the_single_receive() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let mut writer = None;
    start_hover(&mut state, &conn, true, &mut writer);
    state.events.clear();
    let past_hover_budget = Instant::now() + super::READ_TIMEOUT + Duration::from_millis(25);
    while Instant::now() < past_hover_budget {
        assert!(
            !reader
                .poll(None, false, Some(READ_POLL))
                .expect("poll a still-hovering pipe")
                .transfers,
            "hover elapsed must not expire a receive before release"
        );
    }
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drag_events(
        |_| (None, true),
        |_, _, _| panic!("the live hover read must remain the sole receive"),
    );
    assert!(state.events.is_empty());
    write_short_uri(writer.expect("the original hover writer is still usable"));
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(
        matches!(heard(&state).as_slice(), [InputEvent::FileDropped { files: paths, .. }]
        if native_file_paths(paths) == [PathBuf::from("/example.txt")])
    );
}

fn native_file_paths(files: &[DroppedFile]) -> Vec<PathBuf> {
    files
        .iter()
        .map(|file| file.path().expect("desktop path").to_owned())
        .collect()
}

#[test]
fn a_drag_that_enters_another_window_ends_the_hover_in_the_first() {
    let [left, right] = [surface(), surface()].map(Some);
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let hover = |state: &mut State, surface| {
        let drag = &mut state.seats.get_mut(&7).expect("seat").drag;
        drag.surface = surface;
        drag.offer.get_or_insert_with(|| DragOffer {
            offer: wl_data_offer::WlDataOffer::inert(conn.backend().downgrade()),
            serial: 1,
            files: true,
            paths: super::DragPaths::Ready(vec![DroppedFile::from_path("/file")]),
        });
        let motion = wl_data_device::Event::Motion {
            time: 0,
            x: 1.0,
            y: 1.0,
        };
        state.drags.push((7, motion));
        state.dispatch_drags(|_| (None, true));
        std::mem::take(&mut state.events)
    };
    assert!(matches!(
        hover(&mut state, left).as_slice(),
        [(over, InputEvent::FileHovered { .. })] if *over == left
    ));
    assert!(matches!(
        hover(&mut state, right).as_slice(),
        [
            (from, InputEvent::FileHoverCancelled),
            (over, InputEvent::FileHovered { .. })
        ] if *from == left && *over == right
    ));
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drags(|_| (None, true));
    assert!(matches!(
        state.events.as_slice(),
        [(over, InputEvent::FileDropped { .. }), ..] if *over == right
    ));
}

/// Returns the name of a new surface.
fn surface() -> SurfaceId {
    let mut harness = Harness::new(10.0, 10.0, 1.0, panel);
    harness.app().root_surface()
}

#[test]
fn files_that_arrive_late_stay_with_the_window_they_were_dropped_on() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let [dropped_on, later] = [surface(), surface()].map(Some);
    let mut writer = None;
    state.seats.get_mut(&7).expect("seat").drag.surface = dropped_on;
    start_hover(&mut state, &conn, true, &mut writer);
    state.events.clear();
    state.drags.push((7, wl_data_device::Event::Drop));
    state.dispatch_drags(|_| (later, true));
    write_short_uri(writer.expect("prefetch writer"));
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(matches!(
        state.events.as_slice(),
        [(over, InputEvent::FileDropped { .. })] if *over == dropped_on
    ));
}

#[test]
fn a_drop_of_a_window_that_hid_leaves_the_next_drop_alone() {
    let Some((conn, mut state)) = inert_seats() else {
        return;
    };
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    state.transfers = Some(transfers);
    let [first, second] = [surface(), surface()].map(Some);
    let mut drop_on = |over| {
        let mut writer = None;
        state.seats.get_mut(&7).expect("seat").drag.surface = over;
        start_hover(&mut state, &conn, true, &mut writer);
        state.drags.push((7, wl_data_device::Event::Drop));
        state.dispatch_drags(|_| (over, true));
        writer.expect("prefetch writer")
    };
    let [early, late] = [first, second].map(&mut drop_on);
    for dropping in state.drops.values_mut() {
        dropping.surface.take_if(|over| Some(*over) == first);
    }
    state.events.clear();

    write_short_uri(early);
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(state.events.is_empty(), "{:?}", state.events);
    assert_eq!(state.drops.len(), 1);

    write_short_uri(late);
    pump_drag_result(&mut reader);
    state.finish_transfers();
    assert!(matches!(
        state.events.as_slice(),
        [(over, InputEvent::FileDropped { .. })] if *over == second
    ));
}

#[test]
fn a_reader_that_ends_waits_for_nothing_even_after_it_took_the_news() {
    let (transfers, mut reader) = super::Transfers::pair().expect("transfer link");
    transfers.end();
    reader
        .poll(None, false, Some(Duration::ZERO))
        .expect("the reader polls");
    let since = Instant::now();
    let most = Duration::from_secs(5);
    reader
        .poll(None, false, Some(most))
        .expect("the reader polls");
    assert!(since.elapsed() < most, "the thread would never end");
}
