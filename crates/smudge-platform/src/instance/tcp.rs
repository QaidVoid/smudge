//! The meeting place on Windows: a port of this machine alone, and a file that only the
//! person can read, which names the port and the secrets for it.
//!
//! Every user of the machine can connect to the port, and one could take a port that a
//! process left behind. So each side proves that it has read the file before anything of
//! the person goes over the connection.

use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{InstanceError, Stream, limit, read_by};

/// Returns the directory of the person for the data of apps on this machine.
#[cfg(windows)]
pub(super) fn directory() -> Result<PathBuf, InstanceError> {
    let directory = super::named_directory("LOCALAPPDATA")?;
    directory
        .is_dir()
        .then_some(directory)
        .ok_or(InstanceError::UnsafeDirectory)
}

/// How long the other side may take to prove itself. It does so on a thread that does
/// nothing else, and a stranger must not hold the look for the right one up.
const PROOF: Duration = Duration::from_millis(500);

/// What one side sends to prove that it has read the file.
type Secret = [u8; 16];

/// What the file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Endpoint {
    port: u16,
    /// What the process that connects sends.
    question: Secret,
    /// What the one that listens sends back.
    answer: Secret,
}

impl Endpoint {
    fn new(port: u16) -> Endpoint {
        let hash = RandomState::new();
        let part = |place: u8| hash.hash_one(place).to_be_bytes();
        let secret = |place: u8| {
            let mut secret = [0; 16];
            secret[..8].copy_from_slice(&part(place));
            secret[8..].copy_from_slice(&part(place + 1));
            secret
        };
        Endpoint {
            port,
            question: secret(0),
            answer: secret(2),
        }
    }

    fn write(&self) -> String {
        let [question, answer] = [self.question, self.answer].map(u128::from_be_bytes);
        format!("{} {question:032x} {answer:032x}\n", self.port)
    }

    fn read(text: &str) -> Option<Endpoint> {
        let mut parts = text.split_ascii_whitespace();
        let port = parts.next()?.parse().ok()?;
        let mut secret = || {
            let part = parts.next().filter(|part| part.len() == 32)?;
            Some(u128::from_str_radix(part, 16).ok()?.to_be_bytes())
        };
        Some(Endpoint {
            port,
            question: secret()?,
            answer: secret()?,
        })
    }
}

/// The file, and what it says while this process listens.
pub(super) struct Place {
    path: PathBuf,
    own: Option<Endpoint>,
}

impl Place {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "a socket on Unix can refuse a name"
    )]
    pub(super) fn new(directory: &Path, app_id: &str) -> Result<Place, InstanceError> {
        Ok(Place {
            path: directory.join(format!("{app_id}.endpoint")),
            own: None,
        })
    }

    /// Puts `endpoint` into the file at once, so that nobody reads a part of it.
    fn publish(&self, endpoint: &Endpoint) -> io::Result<()> {
        let draft = self.path.with_extension("endpoint-draft");
        let _ = fs::remove_file(&draft);
        let mut file: File = super::open_private(&draft)?;
        file.write_all(endpoint.write().as_bytes())?;
        drop(file);
        fs::rename(&draft, &self.path)
    }
}

/// Returns the address of `port` on this machine.
fn address(port: u16) -> SocketAddr {
    (Ipv4Addr::LOCALHOST, port).into()
}

impl super::Place for Place {
    type Stream = TcpStream;
    type Listener = TcpListener;

    fn listen(&mut self) -> io::Result<TcpListener> {
        let listener = TcpListener::bind(address(0))?;
        let endpoint = Endpoint::new(listener.local_addr()?.port());
        self.publish(&endpoint)?;
        self.own = Some(endpoint);
        Ok(listener)
    }

    fn accept(listener: &TcpListener) -> io::Result<TcpStream> {
        listener.accept().map(|(stream, _)| stream)
    }

    fn check(&self, stream: &mut TcpStream, until: Instant) -> io::Result<()> {
        let own = self.own.as_ref().ok_or(io::ErrorKind::NotConnected)?;
        let mut asked = Secret::default();
        read_by(stream, &mut asked, until)?;
        if asked != own.question {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        stream.limit_writes(limit(until)?)?;
        stream.write_all(&own.answer)
    }

    fn connect(&self, until: Instant) -> io::Result<Option<TcpStream>> {
        let known = fs::read_to_string(&self.path).ok();
        let Some(known) = known.as_deref().and_then(Endpoint::read) else {
            return Ok(None);
        };
        let until = until.min(Instant::now() + PROOF);
        let meet = || -> io::Result<TcpStream> {
            let mut stream = TcpStream::connect_timeout(&address(known.port), limit(until)?)?;
            stream.limit_writes(limit(until)?)?;
            stream.write_all(&known.question)?;
            let mut answer = Secret::default();
            read_by(&mut stream, &mut answer, until)?;
            if answer != known.answer {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(stream)
        };
        Ok(meet().ok())
    }

    fn wake(&self) -> bool {
        let own = self.own.map(|own| address(own.port));
        own.is_some_and(|own| TcpStream::connect_timeout(&own, super::PATIENCE).is_ok())
    }

    fn clear(&self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Stream for TcpStream {
    fn limit_reads(&self, time: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(time))
    }

    fn limit_writes(&self, time: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(time))
    }
}
