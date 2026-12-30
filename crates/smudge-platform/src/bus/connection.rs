//! One conversation with a message bus, over a socket that never blocks once the bus let
//! this side in.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::Path;
use std::time::Duration;

use super::wire::{CALL, Head, LONGEST, Message, Out, Parsed};

/// How long the bus may take for each step of letting this side in.
const PATIENCE: Duration = Duration::from_secs(5);

/// How much one turn reads at most, so that everything else has its turn too.
const GULP: usize = 1 << 20;

pub(super) const BUS: &str = "org.freedesktop.DBus";

pub(super) struct Connection {
    stream: UnixStream,
    /// What arrived and is not read yet.
    came: Vec<u8>,
    /// What waits until the bus takes it, and how much of that it took.
    leaves: Vec<u8>,
    taken: usize,
    serial: u32,
    /// The name of this side on the bus.
    pub(super) name: String,
}

impl Connection {
    /// Connects to the session bus of the environment.
    pub(super) fn open_session() -> Option<Connection> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        let runtime = std::env::var_os("XDG_RUNTIME_DIR");
        Connection::first(session(address.as_deref(), runtime.as_deref()))
    }

    /// Connects to the first bus of `addresses` that lets this side in.
    #[cfg(all(feature = "a11y", target_os = "linux"))]
    pub(super) fn open(addresses: &str) -> Option<Connection> {
        Connection::first(sockets(addresses))
    }

    fn first(sockets: Vec<SocketAddr>) -> Option<Connection> {
        sockets.iter().find_map(|socket| {
            let stream = UnixStream::connect_addr(socket).ok()?;
            Connection::enter(stream, rustix::process::geteuid().as_raw())
        })
    }

    /// Lets the bus at the other end of `stream` know the user `user`.
    pub(super) fn enter(mut stream: UnixStream, user: u32) -> Option<Connection> {
        stream.set_read_timeout(Some(PATIENCE)).ok()?;
        stream.set_write_timeout(Some(PATIENCE)).ok()?;
        let mut hello = String::from("\0AUTH EXTERNAL ");
        for digit in user.to_string().chars() {
            hello.extend(['3', digit]);
        }
        hello.push_str("\r\n");
        stream.write_all(hello.as_bytes()).ok()?;
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).ok()?;
            line.push(byte[0]);
            if line.len() > 128 {
                return None;
            }
        }
        if !line.starts_with(b"OK") {
            return None;
        }
        let mut bus = Connection {
            stream,
            came: Vec::new(),
            leaves: b"BEGIN\r\n".to_vec(),
            taken: 0,
            serial: 0,
            name: String::new(),
        };
        let hello = bus.call_bus("Hello", "", Out::default());
        while bus.name.is_empty() {
            if !bus.flush() || !bus.receive() {
                return None;
            }
            let (mut name, mut refused) = (String::new(), false);
            let whole = bus.each(|_, message| {
                if message.answers == hello {
                    name = message.body().str().unwrap_or_default().into();
                    refused = name.is_empty();
                }
            });
            if !whole || refused {
                return None;
            }
            bus.name = name;
        }
        bus.stream.set_nonblocking(true).ok()?;
        Some(bus)
    }

    /// Sends the message of `head` once the socket takes it, and returns its number.
    pub(super) fn send(&mut self, mut head: Head<'_>, body: &Out) -> u32 {
        self.serial = self.serial.checked_add(1).unwrap_or(1);
        head.serial = self.serial;
        head.write(&body.0, &mut self.leaves);
        self.serial
    }

    pub(super) fn call_bus(&mut self, member: &str, signature: &str, body: Out) -> u32 {
        let head = Head {
            kind: CALL,
            path: "/org/freedesktop/DBus",
            interface: BUS,
            member,
            to: BUS,
            signature,
            ..Head::default()
        };
        self.send(head, &body)
    }

    /// Asks for the signals of `rule`, and returns the number of that call.
    pub(super) fn follow(&mut self, rule: &str) -> u32 {
        let mut body = Out::default();
        body.str(rule);
        self.call_bus("AddMatch", "s", body)
    }

    pub(super) fn is_waiting(&self) -> bool {
        !self.leaves.is_empty()
    }

    /// Writes what the socket takes now, and returns whether the bus is there still. One
    /// that takes nothing while more than its longest message waits counts as gone.
    pub(super) fn flush(&mut self) -> bool {
        while self.taken < self.leaves.len() {
            match self.stream.write(&self.leaves[self.taken..]) {
                Ok(0) => return false,
                Ok(count) => self.taken += count,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if self.taken > self.leaves.len() / 2 {
                        self.leaves.drain(..self.taken);
                        self.taken = 0;
                    }
                    return self.leaves.len() - self.taken <= 2 * LONGEST;
                }
                Err(_) => return false,
            }
        }
        self.taken = 0;
        self.leaves.clear();
        self.leaves.shrink_to(GULP);
        true
    }

    /// Reads what is there now, and returns whether the bus is there still.
    pub(super) fn receive(&mut self) -> bool {
        let mut part = [0; 4096];
        let mut left = GULP;
        while left > 0 {
            match self.stream.read(&mut part) {
                Ok(0) => return false,
                Ok(count) => {
                    self.came.extend_from_slice(&part[..count]);
                    left = left.saturating_sub(count);
                    if count < part.len() {
                        return true;
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }
        true
    }

    /// Hands every whole message that arrived to `take`, with the connection, and returns
    /// whether the bytes make sense.
    pub(super) fn each(&mut self, mut take: impl FnMut(&mut Connection, &Message<'_>)) -> bool {
        let mut came = std::mem::take(&mut self.came);
        let mut read = 0;
        let whole = loop {
            match Message::parse(&came[read..]) {
                Parsed::Message(message, length) => {
                    take(self, &message);
                    read += length;
                }
                Parsed::Part => break true,
                Parsed::Broken => break false,
            }
        };
        came.drain(..read);
        came.shrink_to(GULP);
        self.came = came;
        whole
    }
}

impl AsFd for Connection {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

/// Returns where the session bus may be: at the sockets of `address`, or at the known
/// place below `runtime` when that names none.
fn session(address: Option<&str>, runtime: Option<&OsStr>) -> Vec<SocketAddr> {
    let named = sockets(address.unwrap_or_default());
    if !named.is_empty() {
        return named;
    }
    let known = runtime.map(|runtime| Path::new(runtime).join("bus"));
    let known = known.and_then(|path| SocketAddr::from_pathname(path).ok());
    known.into_iter().collect()
}

/// Reads addresses such as `unix:path=/run/user/1000/bus,guid=1`, which `;` separates.
fn sockets(addresses: &str) -> Vec<SocketAddr> {
    addresses.split(';').filter_map(socket).collect()
}

fn socket(address: &str) -> Option<SocketAddr> {
    address.strip_prefix("unix:")?.split(',').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        let value = unescape(value)?;
        match key {
            "path" => SocketAddr::from_pathname(OsStr::from_bytes(&value)).ok(),
            #[cfg(target_os = "linux")]
            "abstract" => {
                use std::os::linux::net::SocketAddrExt;
                SocketAddr::from_abstract_name(value).ok()
            }
            _ => None,
        }
    })
}

fn unescape(text: &str) -> Option<Vec<u8>> {
    let mut bytes = text.bytes();
    let mut plain = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        plain.push(if byte == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
        } else {
            byte
        });
    }
    Some(plain)
}

#[cfg(test)]
#[path = "connection_tests.rs"]
mod tests;
