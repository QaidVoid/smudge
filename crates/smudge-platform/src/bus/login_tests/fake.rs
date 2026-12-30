//! A login manager on a bus of its own, which hands out one end of a pair of sockets for
//! every device.

use std::io::{IoSlice, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::AsFd;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use rustix::net::{RecvFlags, SendAncillaryBuffer, SendAncillaryMessage, SendFlags, recv, sendmsg};

use super::Number;
use crate::bus::tests::fake::{Call, Fake, Field, message, put_signature, put_str, put_u32};

/// The object of the only session, and the name of the login manager on the bus.
pub(crate) const SESSION: &str = "/org/freedesktop/login1/session/_37";
pub(crate) const OWNER: &str = ":1.1";

/// What the login manager says and heard.
#[derive(Default)]
pub(crate) struct State {
    /// The calls since the last look, apart from those that only ask.
    pub(crate) calls: Vec<String>,
    /// Whether it knows no session of the program.
    pub(crate) knows_nobody: bool,
    /// How often it refuses control from now on.
    pub(crate) refusals: usize,
    /// Whether the devices are paused, and whether the session shows.
    pub(crate) pauses: bool,
    pub(crate) hides: bool,
    /// The other ends of the devices.
    pub(crate) given: Vec<(Number, UnixStream)>,
    connections: usize,
    stream: Option<UnixStream>,
}

pub(crate) struct FakeLogin {
    place: std::path::PathBuf,
    state: Arc<Mutex<State>>,
}

impl FakeLogin {
    pub(crate) fn start() -> FakeLogin {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("smudge-login-{}-{next}", std::process::id());
        let place = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&place);
        let listener = UnixListener::bind(&place).expect("a place for the bus");
        let state = Arc::<Mutex<State>>::default();
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming() {
                serve(stream.expect("somebody connects"), &shared);
            }
        });
        FakeLogin { place, state }
    }

    pub(crate) fn sockets(&self) -> Vec<SocketAddr> {
        vec![SocketAddr::from_pathname(&self.place).expect("a short path")]
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the calls since the last look, once there are `count`.
    pub(crate) fn calls(&self, count: usize) -> Vec<String> {
        for _ in 0..500 {
            if self.state().calls.len() >= count {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        std::mem::take(&mut self.state().calls)
    }

    /// Returns the end of the device that it gave last.
    pub(crate) fn end_of(&self, number: Number) -> UnixStream {
        let state = self.state();
        let mut given = state.given.iter().rev();
        let (_, end) = given.find(|(of, _)| *of == number).expect("it was given");
        end.try_clone().expect("a copy")
    }

    /// Sends the signal `member` of `sender` with a body and descriptors.
    pub(crate) fn signal(
        &self,
        sender: &str,
        (member, signature): (&str, &str),
        body: &[u8],
        file: Option<UnixStream>,
    ) {
        let mut fields = vec![
            (1, Field::Path(SESSION)),
            (2, Field::Str("org.freedesktop.login1.Session")),
            (3, Field::Str(member)),
            (7, Field::Str(sender)),
            (8, Field::Signature(signature)),
        ];
        fields.extend(file.is_some().then_some((9, Field::Number(1))));
        let bytes = message(4, 9, &fields, body, false);
        let state = self.state();
        send(state.stream.as_ref().expect("a connection"), &bytes, file);
    }

    pub(crate) fn pause(&self, number: Number, why: &str) {
        let mut body = numbers(number);
        put_str(&mut body, why, false);
        self.signal(OWNER, ("PauseDevice", "uus"), &body, None);
    }

    /// Gives the device back behind a new descriptor.
    pub(crate) fn resume(&self, number: Number) {
        let (end, file) = UnixStream::pair().expect("a pair of sockets");
        self.state().given.push((number, end));
        let mut body = numbers(number);
        put_u32(&mut body, 0, false);
        self.signal(OWNER, ("ResumeDevice", "uuh"), &body, Some(file));
    }

    /// Ends the connection.
    pub(crate) fn hang_up(&self) {
        let stream = self.state().stream.take().expect("a connection");
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }

    /// Returns how many connections there were.
    pub(crate) fn connections(&self) -> usize {
        self.state().connections
    }
}

impl Drop for FakeLogin {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.place);
    }
}

/// Returns whether nobody has the other end of `end` any more.
pub(crate) fn is_closed(end: &UnixStream) -> bool {
    let mut end = end;
    end.set_nonblocking(true).expect("a socket");
    matches!(end.read(&mut [0; 64]), Ok(0))
}

fn numbers((major, minor): Number) -> Vec<u8> {
    let mut body = Vec::new();
    put_u32(&mut body, major, false);
    put_u32(&mut body, minor, false);
    body
}

fn send(mut stream: &UnixStream, bytes: &[u8], file: Option<UnixStream>) {
    let Some(file) = file else {
        return stream.write_all(bytes).expect("the program reads");
    };
    let files = [file.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut beside = SendAncillaryBuffer::new(&mut space);
    assert!(beside.push(SendAncillaryMessage::ScmRights(&files)));
    let parts = [IoSlice::new(bytes)];
    let sent = sendmsg(stream, &parts, &mut beside, SendFlags::empty());
    assert_eq!(sent, Ok(bytes.len()));
}

/// Serves one connection until it ends.
fn serve(stream: UnixStream, shared: &Mutex<State>) {
    let state = || shared.lock().unwrap_or_else(PoisonError::into_inner);
    let mut bus = Fake(stream.try_clone().expect("a copy"));
    assert!(bus.line().starts_with("\0AUTH EXTERNAL "));
    bus.write(b"OK 1234567890abcdef\r\n");
    assert_eq!(bus.line(), "NEGOTIATE_UNIX_FD\r\n");
    bus.write(b"AGREE_UNIX_FD\r\n");
    assert_eq!(bus.line(), "BEGIN\r\n");
    state().stream = Some(stream.try_clone().expect("a copy"));
    state().connections += 1;
    while recv(&stream, &mut [0], RecvFlags::PEEK).is_ok_and(|(count, _)| count > 0) {
        let call = bus.call();
        answer(&mut bus, &call, &mut state());
    }
}

fn answer(bus: &mut Fake, call: &Call, state: &mut State) {
    let mut body = Vec::new();
    let text = |body: &mut Vec<u8>, text| put_str(body, text, false);
    let two = || {
        let number = |at: usize| u32::from_le_bytes(call.body[at..at + 4].try_into().unwrap());
        (number(0), number(4))
    };
    let mut refuse = |why: &str| {
        let mut body = Vec::new();
        put_str(&mut body, why, false);
        let fields = [
            (4, Field::Str("org.freedesktop.DBus.Error.Failed")),
            (5, Field::Number(call.serial)),
            (8, Field::Signature("s")),
        ];
        bus.write(&message(3, 9, &fields, &body, false));
    };
    let signature = match &*call.member {
        "Hello" => {
            text(&mut body, ":1.42");
            "s"
        }
        "AddMatch" => "",
        "GetNameOwner" => {
            text(&mut body, OWNER);
            "s"
        }
        "GetSessionByPID" | "GetSession" if state.knows_nobody => {
            return refuse("nobody knows this process");
        }
        "GetSessionByPID" => {
            text(&mut body, SESSION);
            "o"
        }
        "Get" if call.texts()[1] == "Seat" => {
            put_signature(&mut body, "(so)");
            body.resize(body.len().next_multiple_of(8), 0);
            text(&mut body, "seat0");
            text(&mut body, "/org/freedesktop/login1/seat/seat0");
            "v"
        }
        "Get" => {
            put_signature(&mut body, "b");
            put_u32(&mut body, u32::from(!state.hides), false);
            "v"
        }
        "TakeControl" => {
            state.calls.push(format!("TakeControl {}", call.body[0]));
            if let Some(left) = state.refusals.checked_sub(1) {
                state.refusals = left;
                return refuse("another program has it");
            }
            ""
        }
        "TakeDevice" => {
            let number = two();
            state
                .calls
                .push(format!("TakeDevice {}:{}", number.0, number.1));
            let (end, file) = UnixStream::pair().expect("a pair of sockets");
            state.given.push((number, end));
            put_u32(&mut body, 0, false);
            put_u32(&mut body, u32::from(state.pauses), false);
            let fields = [
                (5, Field::Number(call.serial)),
                (8, Field::Signature("hb")),
                (9, Field::Number(1)),
            ];
            return send(&bus.0, &message(2, 9, &fields, &body, false), Some(file));
        }
        "SwitchTo" => {
            state.calls.push(format!("SwitchTo {}", call.body[0]));
            return refuse("not now");
        }
        other => {
            let number = if call.body.len() == 8 {
                format!(" {}:{}", two().0, two().1)
            } else {
                String::new()
            };
            state.calls.push(format!("{other}{number}"));
            ""
        }
    };
    bus.answer(call.serial, signature, &body, false);
}
