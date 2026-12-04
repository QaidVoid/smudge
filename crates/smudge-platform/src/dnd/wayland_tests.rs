//! Headless tests for Wayland file drag events and URI lists.

use std::cell::RefCell;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use wayland_client::protocol::{wl_data_device, wl_data_offer};
use wayland_client::{ConnectError, Connection, Dispatch, Proxy};

use super::{DndState, DragOffer, READ_LIMIT, paths_from_uri_list, read_to_end};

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
    let queue = conn.new_event_queue::<DndState>();
    let backend = conn.backend().downgrade();
    let device = wl_data_device::WlDataDevice::inert(backend.clone());
    let mut state = DndState {
        offer: Some(DragOffer {
            offer: wl_data_offer::WlDataOffer::inert(backend),
            serial: 1,
            files,
        }),
        ..DndState::default()
    };
    Some(move |event| {
        DndState::event(&mut state, &device, event, &(), &conn, &queue.handle());
        std::mem::take(&mut state.events)
    })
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
                    move |paths| heard.borrow_mut().push((name, paths.map(<[_]>::to_vec)))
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
            [InputEvent::FileHovered { paths, position }]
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

#[test]
fn a_pipe_that_ends_yields_what_it_carried() {
    let Ok((reader, mut writer)) = std::io::pipe() else {
        panic!("a pipe");
    };
    let sender = std::thread::spawn(move || writer.write_all(b"file:///tmp/a.txt\r\n").is_ok());

    let received = read_to_end(reader, Duration::from_secs(1));

    assert!(sender.join().expect("the sender"));
    assert_eq!(received, Some(b"file:///tmp/a.txt\r\n".to_vec()));
}

#[test]
fn a_pipe_over_the_limit_yields_nothing() {
    let Ok((reader, mut writer)) = std::io::pipe() else {
        panic!("a pipe");
    };
    let payload = vec![b'x'; READ_LIMIT + 1];
    // A source that streams past the limit loses its pipe when the read
    // gives up, so the sender's outcome says nothing here.
    let sender = std::thread::spawn(move || {
        let _ = writer.write_all(&payload);
    });

    let received = read_to_end(reader, Duration::from_secs(5));

    sender.join().expect("the sender");
    assert_eq!(received, None);
}

#[test]
fn an_escape_that_is_not_one_stays_as_it_is() {
    let list = b"file:///tmp/100%.txt\r\n";

    assert_eq!(paths_from_uri_list(list), [PathBuf::from("/tmp/100%.txt")]);
}
