use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::net::SocketAddr;
use std::thread;

use super::{Connection, session, sockets};
use crate::bus::tests::fake::{Fake, Field, message, put_str};
use crate::bus::wire::{CALL, Head, Out, SIGNAL};

fn paths(sockets: &[SocketAddr]) -> Vec<&str> {
    let paths = sockets.iter().map(|one| one.as_pathname()?.to_str());
    paths.map(|path| path.unwrap_or("no path")).collect()
}

#[test]
fn an_address_names_a_socket_with_its_escapes() {
    use std::os::unix::ffi::OsStrExt;
    let named = sockets("unix:guid=1,path=/run/a%20b;tcp:host=x;unix:tmpdir=/x;unix:path=/c");
    assert_eq!(paths(&named), ["/run/a b", "/c"]);
    let bytes = sockets("unix:path=/run/%ff");
    let path = bytes[0]
        .as_pathname()
        .map(|path| path.as_os_str().as_bytes());
    assert_eq!(path, Some(&b"/run/\xff"[..]));
    for none in ["", "unix:", "unix:path=/a%2", "unix:path=/a%zz", "path=/a"] {
        assert!(sockets(none).is_empty(), "{none}");
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::linux::net::SocketAddrExt;
        let named = sockets("unix:abstract=/run/x%2d1,guid=1");
        assert_eq!(named[0].as_abstract_name(), Some(&b"/run/x-1"[..]));
    }
}

#[test]
fn a_session_without_an_address_has_the_known_place() {
    let runtime = Some(OsStr::new("/run/user/7"));
    assert_eq!(paths(&session(None, runtime)), ["/run/user/7/bus"]);
    let none = session(Some("unix:tmpdir=/x"), runtime);
    assert_eq!(paths(&none), ["/run/user/7/bus"]);
    assert_eq!(paths(&session(Some("unix:path=/b"), runtime)), ["/b"]);
    assert!(session(None, None).is_empty());
}

/// Connects to a bus that does what `script` says.
fn enter(script: impl FnOnce(&mut Fake) + Send + 'static) -> Option<Connection> {
    let (mut bus, socket) = Fake::pair();
    let bus = thread::spawn(move || script(&mut bus));
    let entered = Connection::enter(socket, 1000);
    bus.join().expect("the bus did all of it");
    entered
}

#[test]
fn a_bus_lets_the_user_in_and_names_it() {
    let entered = enter(Fake::accept).expect("the bus takes the user");
    assert_eq!(entered.name, ":1.42");
}

#[test]
fn only_the_answer_to_the_first_call_names_this_side() {
    let entered = enter(|bus| {
        let hello = bus.greet();
        let mut name = vec![];
        put_str(&mut name, ":1.99", false);
        bus.answer(hello.serial + 1, "s", &name, false);
        bus.refuse(hello.serial + 7);
        name.clear();
        put_str(&mut name, ":1.42", true);
        bus.answer(hello.serial, "s", &name, true);
        name.clear();
        put_str(&mut name, ":1.99", false);
        bus.answer(hello.serial + 2, "s", &name, false);
    });
    assert_eq!(entered.expect("the bus takes the user").name, ":1.42");
}

#[test]
fn a_bus_that_refuses_is_none() {
    assert!(
        enter(|bus| {
            bus.line();
            bus.write(b"REJECTED EXTERNAL\r\n");
        })
        .is_none()
    );
    assert!(
        enter(|bus| {
            bus.line();
            bus.write(&[b'O'; 200]);
        })
        .is_none()
    );
    assert!(
        enter(|bus| {
            let hello = bus.greet();
            bus.refuse(hello.serial);
        })
        .is_none()
    );
    assert!(
        enter(|bus| {
            bus.greet();
            bus.write(b"nothing of the protocol");
        })
        .is_none()
    );
    assert!(enter(|bus| drop(bus.greet())).is_none(), "the bus ends");
}

#[test]
fn messages_arrive_whole_however_the_socket_cuts_them() {
    let (mut bus, socket) = Fake::pair();
    let accepts = thread::spawn(move || {
        bus.accept();
        bus
    });
    let mut entered = Connection::enter(socket, 1000).expect("the bus takes the user");
    let mut bus = accepts.join().expect("the bus did all of it");
    let mut bytes = vec![];
    for serial in 1..=3 {
        let body = vec![serial as u8; 5000];
        bytes.extend(message(
            SIGNAL,
            serial,
            &[(3, Field::Str("Told"))],
            &body,
            false,
        ));
    }
    let mut read = vec![];
    for part in bytes.chunks(1777) {
        bus.write(part);
        assert!(entered.receive());
        assert!(entered.each(|_, message| {
            assert_eq!(message.bytes, vec![message.serial as u8; 5000]);
            read.push(message.serial);
        }));
    }
    assert_eq!(read, [1, 2, 3]);
    drop(bus);
    assert!(!entered.receive());
}

#[test]
fn a_bus_that_reads_nothing_holds_nobody_up() {
    let (mut bus, socket) = Fake::pair();
    let accepts = thread::spawn(move || {
        bus.accept();
        bus
    });
    let mut entered = Connection::enter(socket, 1000).expect("the bus takes the user");
    let mut bus = accepts.join().expect("the bus did all of it");
    let mut body = Out::default();
    body.str(&"x".repeat(1 << 20));
    let head = || Head {
        kind: CALL,
        path: "/",
        member: "Take",
        signature: "s",
        ..Head::default()
    };
    for _ in 0..5 {
        entered.send(head(), &body);
        assert!(entered.flush());
    }
    assert!(entered.is_waiting());
    let reads = thread::spawn(move || {
        let calls = (0..5).map(|_| {
            let call = bus.call();
            assert_eq!((call.texts()[0].len(), &*call.member), (1 << 20, "Take"));
            call.serial
        });
        let calls: Vec<_> = calls.collect();
        (bus, calls)
    });
    while entered.is_waiting() {
        assert!(entered.flush());
        thread::yield_now();
    }
    let (mut bus, calls) = reads.join().expect("the bus reads all of it");
    assert_eq!(calls, [2, 3, 4, 5, 6]);
    drop(entered);
    assert_eq!(bus.0.read(&mut [0]).expect("the end"), 0);
}
