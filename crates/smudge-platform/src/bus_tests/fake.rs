//! A message bus of a test, which writes and reads every byte apart from the code under
//! test, so a mistake that both make cannot pass.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// How long the other side may take.
const PATIENCE: Duration = Duration::from_secs(10);

/// A value of a header field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Field<'a> {
    Str(&'a str),
    Path(&'a str),
    Signature(&'a str),
    Number(u32),
    /// Any other type, with the bytes of its value and where they start.
    Other(&'a str, usize, &'a [u8]),
}

fn align(out: &mut Vec<u8>, to: usize) {
    while !out.len().is_multiple_of(to) {
        out.push(0);
    }
}

pub(crate) fn put_u32(out: &mut Vec<u8>, value: u32, big: bool) {
    align(out, 4);
    out.extend(if big {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    });
}

pub(crate) fn put_str(out: &mut Vec<u8>, value: &str, big: bool) {
    put_u32(out, value.len() as u32, big);
    out.extend(value.as_bytes());
    out.push(0);
}

pub(crate) fn put_signature(out: &mut Vec<u8>, value: &str) {
    out.push(value.len() as u8);
    out.extend(value.as_bytes());
    out.push(0);
}

/// Writes the variant of a number that is not signed.
pub(crate) fn put_number(out: &mut Vec<u8>, value: u32, big: bool) {
    put_signature(out, "u");
    put_u32(out, value, big);
}

/// Writes the variant of a color.
pub(crate) fn put_color(out: &mut Vec<u8>, rgb: [f64; 3], big: bool) {
    put_signature(out, "(ddd)");
    align(out, 8);
    for one in rgb {
        out.extend(if big {
            one.to_be_bytes()
        } else {
            one.to_le_bytes()
        });
    }
}

/// Lays out a message.
pub(crate) fn message(
    kind: u8,
    serial: u32,
    fields: &[(u8, Field<'_>)],
    body: &[u8],
    big: bool,
) -> Vec<u8> {
    let mut block = Vec::new();
    for (code, field) in fields {
        align(&mut block, 8);
        block.push(*code);
        match *field {
            Field::Str(text) => {
                put_signature(&mut block, "s");
                put_str(&mut block, text, big);
            }
            Field::Path(text) => {
                put_signature(&mut block, "o");
                put_str(&mut block, text, big);
            }
            Field::Signature(text) => {
                put_signature(&mut block, "g");
                put_signature(&mut block, text);
            }
            Field::Number(number) => put_number(&mut block, number, big),
            Field::Other(signature, start, value) => {
                put_signature(&mut block, signature);
                align(&mut block, start);
                block.extend(value);
            }
        }
    }
    let mut out = vec![if big { b'B' } else { b'l' }, kind, 0, 1];
    for number in [body.len() as u32, serial, block.len() as u32] {
        put_u32(&mut out, number, big);
    }
    out.extend(block);
    align(&mut out, 8);
    out.extend(body);
    out
}

/// A call that arrived, as far as the tests look at it.
#[derive(Debug)]
pub(crate) struct Call {
    pub(crate) serial: u32,
    pub(crate) path: String,
    pub(crate) interface: String,
    pub(crate) member: String,
    pub(crate) to: String,
    pub(crate) signature: String,
    pub(crate) body: Vec<u8>,
}

impl Call {
    /// Returns the texts of a body that holds nothing else.
    pub(crate) fn texts(&self) -> Vec<String> {
        let (mut texts, mut at) = (Vec::new(), 0);
        while at < self.body.len() {
            at = at.next_multiple_of(4);
            let (text, next) = read_str(&self.body, at);
            texts.push(text);
            at = next;
        }
        texts
    }
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn read_str(bytes: &[u8], at: usize) -> (String, usize) {
    let end = at + 4 + read_u32(bytes, at) as usize;
    assert_eq!(bytes[end], 0, "a text ends with a zero");
    let text = String::from_utf8(bytes[at + 4..end].to_vec());
    (text.expect("a text"), end + 1)
}

/// The bus itself.
pub(crate) struct Fake(pub(crate) UnixStream);

impl Fake {
    /// Returns a bus and the socket of whoever connects to it.
    pub(crate) fn pair() -> (Fake, UnixStream) {
        let (bus, other) = UnixStream::pair().expect("a pair of sockets");
        bus.set_read_timeout(Some(PATIENCE)).expect("a time limit");
        bus.set_write_timeout(Some(PATIENCE)).expect("a time limit");
        (Fake(bus), other)
    }

    pub(crate) fn line(&mut self) -> String {
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") {
            let mut byte = [0];
            self.0.read_exact(&mut byte).expect("a line");
            line.push(byte[0]);
        }
        String::from_utf8(line).expect("a text")
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).expect("the other side reads");
    }

    /// Lets the user 1000 in, up to the first call, which it returns.
    pub(crate) fn greet(&mut self) -> Call {
        assert_eq!(self.line(), "\0AUTH EXTERNAL 31303030\r\n");
        self.write(b"OK 1234567890abcdef\r\n");
        assert_eq!(self.line(), "BEGIN\r\n");
        self.call()
    }

    /// Lets the user 1000 in and names it.
    pub(crate) fn accept(&mut self) {
        let hello = self.greet();
        assert_eq!(
            (&*hello.path, &*hello.interface, &*hello.member, &*hello.to),
            (
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "Hello",
                "org.freedesktop.DBus"
            )
        );
        assert_eq!((&*hello.signature, hello.body.len()), ("", 0));
        let mut name = Vec::new();
        put_str(&mut name, ":1.42", false);
        self.answer(hello.serial, "s", &name, false);
    }

    /// Reads the next call.
    pub(crate) fn call(&mut self) -> Call {
        let mut head = [0; 16];
        self.0.read_exact(&mut head).expect("a call");
        assert_eq!(
            [head[0], head[1], head[3]],
            [b'l', 1, 1],
            "a call of version one"
        );
        let (length, serial) = (read_u32(&head, 4) as usize, read_u32(&head, 8));
        assert_ne!(serial, 0);
        let fields = read_u32(&head, 12) as usize;
        let mut rest = vec![0; fields.next_multiple_of(8) + length];
        self.0.read_exact(&mut rest).expect("all of the call");
        let body = rest.split_off(fields.next_multiple_of(8));
        let mut call = Call {
            serial,
            path: String::new(),
            interface: String::new(),
            member: String::new(),
            to: String::new(),
            signature: String::new(),
            body,
        };
        let mut at = 0;
        while at < fields {
            at = at.next_multiple_of(8);
            let (code, kind) = (rest[at], rest[at + 2]);
            assert_eq!((rest[at + 1], rest[at + 3]), (1, 0), "a type of one letter");
            at += 4;
            let slot = match (code, kind) {
                (1, b'o') => &mut call.path,
                (2, b's') => &mut call.interface,
                (3, b's') => &mut call.member,
                (6, b's') => &mut call.to,
                (8, b'g') => {
                    let end = at + 1 + usize::from(rest[at]);
                    call.signature = String::from_utf8_lossy(&rest[at + 1..end]).into();
                    at = end + 1;
                    continue;
                }
                other => panic!("no call has the field {other:?}"),
            };
            (*slot, at) = read_str(&rest, at);
        }
        call
    }

    pub(crate) fn answer(&mut self, call: u32, signature: &str, body: &[u8], big: bool) {
        let mut fields = vec![(5, Field::Number(call))];
        if !signature.is_empty() {
            fields.push((8, Field::Signature(signature)));
        }
        self.write(&message(2, 9, &fields, body, big));
    }

    pub(crate) fn refuse(&mut self, call: u32) {
        let name = "org.freedesktop.DBus.Error.UnknownMethod";
        let fields = [(4, Field::Str(name)), (5, Field::Number(call))];
        self.write(&message(3, 9, &fields, &[], false));
    }

    /// Fails unless the other side closes the connection without another word.
    pub(crate) fn ends(&mut self) {
        let mut rest = Vec::new();
        self.0
            .read_to_end(&mut rest)
            .expect("the other side closes");
        assert_eq!(rest, [], "nothing more comes");
    }
}
