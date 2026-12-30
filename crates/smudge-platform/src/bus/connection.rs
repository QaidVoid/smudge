//! One conversation with a message bus, over a socket that never blocks once the bus let
//! this side in.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
#[cfg(all(feature = "kms", target_os = "linux"))]
use std::os::fd::OwnedFd;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::Path;
use std::time::Duration;

#[cfg(all(feature = "kms", target_os = "linux"))]
use super::files::{Files, MOST};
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
    /// The descriptors that came, on a bus that was asked for them.
    #[cfg(all(feature = "kms", target_os = "linux"))]
    files: Option<Files>,
    /// Those of the message that is being read.
    #[cfg(all(feature = "kms", target_os = "linux"))]
    pub(super) held: Vec<OwnedFd>,
}

impl Connection {
    /// Connects to the session bus of the environment.
    pub(super) fn open_session() -> Option<Connection> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        let runtime = std::env::var_os("XDG_RUNTIME_DIR");
        Connection::first(session(address.as_deref(), runtime.as_deref()))
    }

    /// Connects to the system bus at the first of `sockets` that has one, which also hands
    /// over descriptors.
    #[cfg(all(feature = "kms", target_os = "linux"))]
    pub(super) fn open_system(sockets: &[SocketAddr]) -> Option<Connection> {
        sockets.iter().find_map(|socket| {
            let stream = UnixStream::connect_addr(socket).ok()?;
            Connection::greet(stream, rustix::process::geteuid().as_raw(), true)
        })
    }

    /// Connects to the first bus of `addresses` that lets this side in.
    #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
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
    pub(super) fn enter(stream: UnixStream, user: u32) -> Option<Connection> {
        Connection::greet(stream, user, false)
    }

    /// Does the same, and asks for descriptors beside the messages if it `takes_files`.
    fn greet(mut stream: UnixStream, user: u32, takes_files: bool) -> Option<Connection> {
        stream.set_read_timeout(Some(PATIENCE)).ok()?;
        stream.set_write_timeout(Some(PATIENCE)).ok()?;
        let mut hello = String::from("\0AUTH EXTERNAL ");
        for digit in user.to_string().chars() {
            hello.extend(['3', digit]);
        }
        hello.push_str("\r\n");
        stream.write_all(hello.as_bytes()).ok()?;
        if !answer(&mut stream)?.starts_with(b"OK") {
            return None;
        }
        if takes_files {
            stream.write_all(b"NEGOTIATE_UNIX_FD\r\n").ok()?;
            if !answer(&mut stream)?.starts_with(b"AGREE_UNIX_FD") {
                return None;
            }
        }
        let mut bus = Connection {
            stream,
            came: Vec::new(),
            leaves: b"BEGIN\r\n".to_vec(),
            taken: 0,
            serial: 0,
            name: String::new(),
            #[cfg(all(feature = "kms", target_os = "linux"))]
            files: takes_files.then(Files::default),
            #[cfg(all(feature = "kms", target_os = "linux"))]
            held: Vec::new(),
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
            match self.read(&mut part) {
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

    #[cfg(not(all(feature = "kms", target_os = "linux")))]
    fn read(&mut self, part: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(part)
    }

    #[cfg(all(feature = "kms", target_os = "linux"))]
    fn read(&mut self, part: &mut [u8]) -> std::io::Result<usize> {
        use rustix::net::{
            RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, recvmsg,
        };
        let Some(files) = &mut self.files else {
            return self.stream.read(part);
        };
        let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST))];
        let mut beside = RecvAncillaryBuffer::new(&mut space);
        let mut parts = [std::io::IoSliceMut::new(part)];
        let read = recvmsg(
            &self.stream,
            &mut parts,
            &mut beside,
            RecvFlags::CMSG_CLOEXEC,
        )?;
        let came = beside.drain().filter_map(|one| match one {
            RecvAncillaryMessage::ScmRights(files) => Some(files),
            _ => None,
        });
        let fits = files.arrive(read.bytes, came.flatten());
        if !fits || read.flags.contains(ReturnFlags::CTRUNC) {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(read.bytes)
    }

    /// Hands every whole message that arrived to `take`, with the connection, and returns
    /// whether the bytes make sense. Descriptors that came with a message and that `take`
    /// leaves are closed after it.
    pub(super) fn each(&mut self, mut take: impl FnMut(&mut Connection, &Message<'_>)) -> bool {
        let mut came = std::mem::take(&mut self.came);
        let mut read = 0;
        let whole = loop {
            match Message::parse(&came[read..]) {
                Parsed::Message(message, length) => {
                    #[cfg(all(feature = "kms", target_os = "linux"))]
                    if let Some(files) = &mut self.files {
                        let Some(own) = files.next(length, message.files) else {
                            break false;
                        };
                        self.held = own;
                    }
                    take(self, &message);
                    #[cfg(all(feature = "kms", target_os = "linux"))]
                    self.held.clear();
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

/// Reads a line of the bus that lets this side in.
fn answer(stream: &mut UnixStream) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    while !line.ends_with(b"\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).ok()?;
        line.push(byte[0]);
        if line.len() > 128 {
            return None;
        }
    }
    Some(line)
}

/// Returns where the system bus may be: at the sockets of `address`, or at the known place
/// when that is not given.
#[cfg(all(feature = "kms", target_os = "linux"))]
pub(super) fn system(address: Option<&str>) -> Vec<SocketAddr> {
    sockets(address.unwrap_or("unix:path=/run/dbus/system_bus_socket"))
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
