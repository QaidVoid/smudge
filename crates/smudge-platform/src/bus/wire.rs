//! The bytes of messages: one writer and one reader for every type that occurs.
//!
//! Nothing that arrives is trusted. A length is held against what is there before anything
//! uses it, nested types end at a fixed depth, and what makes no sense reads as nothing.

/// What a message is.
pub(super) const CALL: u8 = 1;
pub(super) const RETURN: u8 = 2;
pub(super) const ERROR: u8 = 3;
pub(super) const SIGNAL: u8 = 4;

/// The flag of a call that wants no answer.
#[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
pub(super) const NO_REPLY: u8 = 1;

/// The longest message of the protocol.
pub(super) const LONGEST: usize = 128 << 20;

/// The longest array of the protocol.
pub(super) const LONGEST_ARRAY: usize = 64 << 20;

/// How deep the protocol nests types.
const DEEPEST: u8 = 64;

/// Writes values, each at its alignment from the start of the body.
#[derive(Default)]
pub(super) struct Out(pub(super) Vec<u8>);

impl Out {
    pub(super) fn align(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    pub(super) fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    pub(super) fn u32(&mut self, value: u32) {
        self.align(4);
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes a string or an object path. The protocol has no text with a zero byte, so
    /// a text ends before its first one.
    pub(super) fn str(&mut self, value: &str) {
        let value = value.split('\0').next().unwrap_or_default();
        self.u32(value.len() as u32);
        self.0.extend_from_slice(value.as_bytes());
        self.0.push(0);
    }

    pub(super) fn signature(&mut self, value: &str) {
        self.0.push(value.len() as u8);
        self.0.extend_from_slice(value.as_bytes());
        self.0.push(0);
    }

    /// Writes an array whose items start at `align`.
    pub(super) fn array(&mut self, align: usize, items: impl FnOnce(&mut Out)) {
        self.u32(0);
        let length = self.0.len() - 4;
        self.align(align);
        let start = self.0.len();
        items(self);
        let bytes = (self.0.len() - start) as u32;
        self.0[length..length + 4].copy_from_slice(&bytes.to_le_bytes());
    }
}

/// The types that only the tree of a window has.
#[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
impl Out {
    pub(super) fn i32(&mut self, value: i32) {
        self.u32(value.cast_unsigned());
    }

    pub(super) fn bool(&mut self, value: bool) {
        self.u32(value.into());
    }

    pub(super) fn f64(&mut self, value: f64) {
        self.align(8);
        self.0.extend_from_slice(&value.to_le_bytes());
    }
}

/// Reads values, each at its alignment from the start of the body.
#[derive(Clone)]
pub(super) struct In<'a> {
    bytes: &'a [u8],
    at: usize,
    big: bool,
}

impl<'a> In<'a> {
    pub(super) fn new(bytes: &'a [u8], big: bool) -> In<'a> {
        In { bytes, at: 0, big }
    }

    /// Returns whether the reading is before `end`.
    pub(super) fn is_before(&self, end: usize) -> bool {
        self.at < end
    }

    /// Returns whether everything is read.
    pub(super) fn is_done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    pub(super) fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    pub(super) fn u8(&mut self) -> Option<u8> {
        let byte = self.bytes.get(self.at).copied()?;
        self.at += 1;
        Some(byte)
    }

    pub(super) fn u32(&mut self) -> Option<u32> {
        self.align(4);
        let four = self.bytes.get(self.at..)?.first_chunk()?;
        self.at += 4;
        let read = if self.big {
            u32::from_be_bytes
        } else {
            u32::from_le_bytes
        };
        Some(read(*four))
    }

    pub(super) fn f64(&mut self) -> Option<f64> {
        self.align(8);
        let eight = self.bytes.get(self.at..)?.first_chunk()?;
        self.at += 8;
        let read = if self.big {
            f64::from_be_bytes
        } else {
            f64::from_le_bytes
        };
        Some(read(*eight))
    }

    pub(super) fn str(&mut self) -> Option<&'a str> {
        let length = self.u32()? as usize;
        self.text(length)
    }

    pub(super) fn signature(&mut self) -> Option<&'a str> {
        let length = self.u8()?.into();
        self.text(length)
    }

    fn text(&mut self, length: usize) -> Option<&'a str> {
        let end = self.at.checked_add(length)?;
        let text = std::str::from_utf8(self.bytes.get(self.at..end)?).ok()?;
        if self.bytes.get(end) != Some(&0) || text.contains('\0') {
            return None;
        }
        self.at = end + 1;
        Some(text)
    }

    /// Reads the length of an array whose items start at `align`, and returns where it
    /// ends.
    pub(super) fn array(&mut self, align: usize) -> Option<usize> {
        let length = self.u32()? as usize;
        self.align(align);
        let end = self.at.checked_add(length)?;
        (length <= LONGEST_ARRAY && end <= self.bytes.len()).then_some(end)
    }

    /// Passes over a value of the one type that `signature` names.
    pub(super) fn skip(&mut self, signature: &str) -> Option<()> {
        self.pass(signature.as_bytes(), DEEPEST)?
            .is_empty()
            .then_some(())
    }

    /// Passes over a value of the first type of `kinds`, and returns the other types.
    fn pass<'k>(&mut self, kinds: &'k [u8], depth: u8) -> Option<&'k [u8]> {
        let deeper = depth.checked_sub(1)?;
        let (first, mut rest) = kinds.split_first()?;
        match first {
            b'y' => drop(self.u8()?),
            b'n' | b'q' => {
                self.align(2);
                self.u8().and_then(|_| self.u8())?;
            }
            b'b' | b'i' | b'u' | b'h' => drop(self.u32()?),
            b'x' | b't' | b'd' => drop(self.f64()?),
            b's' | b'o' => drop(self.str()?),
            b'g' => drop(self.signature()?),
            b'v' => {
                let kind = self.signature()?;
                if !self.pass(kind.as_bytes(), deeper)?.is_empty() {
                    return None;
                }
            }
            b'(' => {
                self.align(8);
                while *rest.first()? != b')' {
                    rest = self.pass(rest, deeper)?;
                }
                rest = &rest[1..];
            }
            b'a' => {
                let align = match rest.first()? {
                    b'y' | b'g' | b'v' => 1,
                    b'n' | b'q' => 2,
                    b'x' | b't' | b'd' | b'(' | b'{' => 8,
                    _ => 4,
                };
                self.at = self.array(align)?;
                rest = complete(rest, deeper)?;
            }
            _ => return None,
        }
        Some(rest)
    }
}

/// The types that only the tree of a window has.
#[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
impl In<'_> {
    pub(super) fn i32(&mut self) -> Option<i32> {
        self.u32().map(u32::cast_signed)
    }
}

/// Returns what follows the first type of `kinds`.
fn complete(kinds: &[u8], depth: u8) -> Option<&[u8]> {
    let deeper = depth.checked_sub(1)?;
    let (first, mut rest) = kinds.split_first()?;
    match first {
        b'a' => complete(rest, deeper),
        b'(' | b'{' => {
            let end = if *first == b'(' { b')' } else { b'}' };
            while *rest.first()? != end {
                rest = complete(rest, deeper)?;
            }
            Some(&rest[1..])
        }
        b')' | b'}' => None,
        _ => Some(rest),
    }
}

/// The head of a message to send.
#[derive(Default)]
pub(super) struct Head<'a> {
    pub(super) kind: u8,
    pub(super) serial: u32,
    pub(super) path: &'a str,
    pub(super) interface: &'a str,
    pub(super) member: &'a str,
    pub(super) error: &'a str,
    pub(super) answers: u32,
    pub(super) to: &'a str,
    pub(super) signature: &'a str,
}

impl Head<'_> {
    /// Adds the message with `body` to `out`.
    pub(super) fn write(&self, body: &[u8], out: &mut Vec<u8>) {
        let mut head = Out::default();
        for byte in [b'l', self.kind, 0, 1] {
            head.u8(byte);
        }
        head.u32(body.len() as u32);
        head.u32(self.serial);
        head.array(8, |out| {
            for (code, value) in [
                (1, self.path),
                (2, self.interface),
                (3, self.member),
                (4, self.error),
                (6, self.to),
            ] {
                if !value.is_empty() {
                    out.align(8);
                    out.u8(code);
                    out.signature(if code == 1 { "o" } else { "s" });
                    out.str(value);
                }
            }
            if self.answers != 0 {
                out.align(8);
                out.u8(5);
                out.signature("u");
                out.u32(self.answers);
            }
            if !self.signature.is_empty() {
                out.align(8);
                out.u8(8);
                out.signature("g");
                out.signature(self.signature);
            }
        });
        head.align(8);
        out.append(&mut head.0);
        out.extend_from_slice(body);
    }
}

/// A message that arrived.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Message<'a> {
    pub(super) kind: u8,
    pub(super) flags: u8,
    pub(super) serial: u32,
    pub(super) answers: u32,
    pub(super) path: &'a str,
    pub(super) interface: &'a str,
    pub(super) member: &'a str,
    pub(super) sender: &'a str,
    pub(super) to: &'a str,
    pub(super) signature: &'a str,
    /// How many descriptors it says came with it.
    pub(super) files: u32,
    pub(super) big: bool,
    pub(super) bytes: &'a [u8],
}

/// What the bytes so far hold.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Parsed<'a> {
    /// A whole message, and how long it is.
    Message(Message<'a>, usize),
    /// The start of one.
    Part,
    /// Nothing that can be read on from.
    Broken,
}

impl<'a> Message<'a> {
    pub(super) fn parse(bytes: &'a [u8]) -> Parsed<'a> {
        let Some(first) = bytes.first_chunk::<16>() else {
            return Parsed::Part;
        };
        let big = match (first[0], first[3]) {
            (b'l', 1) => false,
            (b'B', 1) => true,
            _ => return Parsed::Broken,
        };
        let mut fixed = In::new(first, big);
        fixed.at = 4;
        let mut number = || fixed.u32().unwrap_or_default();
        let (body, serial, fields) = (number() as usize, number(), number() as usize);
        if body > LONGEST || fields > LONGEST_ARRAY || serial == 0 {
            return Parsed::Broken;
        }
        let start = (16 + fields).next_multiple_of(8);
        let length = start + body;
        if length > LONGEST {
            return Parsed::Broken;
        }
        if bytes.len() < length {
            return Parsed::Part;
        }
        let mut message = Message {
            kind: first[1],
            flags: first[2],
            serial,
            big,
            bytes: &bytes[start..length],
            ..Message::default()
        };
        let mut fields = In::new(&bytes[..16 + fields], big);
        fields.at = 16;
        match message.read_fields(fields) {
            Some(()) => Parsed::Message(message, length),
            None => Parsed::Broken,
        }
    }

    fn read_fields(&mut self, mut fields: In<'a>) -> Option<()> {
        while !fields.is_done() {
            fields.align(8);
            let code = fields.u8()?;
            let signature = fields.signature()?;
            let slot = match (code, signature) {
                (1, "o") => &mut self.path,
                (2, "s") => &mut self.interface,
                (3, "s") => &mut self.member,
                (6, "s") => &mut self.to,
                (7, "s") => &mut self.sender,
                (8, "g") => {
                    self.signature = fields.signature()?;
                    continue;
                }
                (5, "u") => {
                    self.answers = fields.u32()?;
                    continue;
                }
                (9, "u") => {
                    self.files = fields.u32()?;
                    continue;
                }
                (1..=9, _) if code != 4 => return None,
                (_, other) => {
                    fields.skip(other)?;
                    continue;
                }
            };
            *slot = fields.str()?;
        }
        Some(())
    }

    pub(super) fn body(&self) -> In<'a> {
        In::new(self.bytes, self.big)
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
