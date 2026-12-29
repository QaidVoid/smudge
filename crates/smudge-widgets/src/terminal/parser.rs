//! The state machine that splits the output of a program into text, control
//! characters and escape sequences.
//!
//! It follows the parser of the DEC terminals, with UTF-8 for text. It keeps
//! no more than one unfinished sequence, whose parts all have a fixed limit,
//! so it takes any bytes, cut anywhere, in constant memory.

/// The most parameters of a control sequence. More of them are dropped.
const MOST_PARAMS: usize = 32;

/// The most bytes of a command to the operating system. A longer one is
/// dropped as a whole.
pub(super) const MOST_COMMAND: usize = 4096;

/// What becomes of a sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Flow {
    /// It is done.
    Done,
    /// It cannot run now and changed nothing. The parser stops in front of its
    /// last byte.
    Wait,
}

/// Receives what the parser finds.
pub(super) trait Perform {
    /// Text without control characters of one byte.
    fn print(&mut self, text: &str);

    /// A control character.
    fn control(&mut self, byte: u8);

    /// An escape sequence of one letter.
    fn escape(&mut self, intermediate: Option<u8>, last: u8) -> Flow;

    /// A control sequence.
    fn sequence(&mut self, params: &Params, last: u8) -> Flow;

    /// A command to the operating system, which ended with a bell or with a
    /// string terminator.
    fn command(&mut self, command: &[u8], bell: bool) -> Flow;
}

/// The parameters of a control sequence.
#[derive(Clone, Debug, Default)]
pub(super) struct Params {
    values: [u16; MOST_PARAMS],
    /// A bit for each value that a colon joins to the one before it.
    joined: u32,
    len: usize,
    /// The mark in front of the parameters, such as a question mark.
    pub(super) private: Option<u8>,
    /// The character between the parameters and the last byte.
    pub(super) intermediate: Option<u8>,
    /// Whether the sequence has a form that none has.
    invalid: bool,
}

impl Params {
    fn clear(&mut self) {
        *self = Params {
            len: 1,
            ..Params::default()
        };
    }

    fn digit(&mut self, digit: u8) {
        if let Some(value) = self.values.get_mut(self.len - 1) {
            *value = value
                .saturating_mul(10)
                .saturating_add(u16::from(digit - b'0'));
        }
    }

    fn next(&mut self, joined: bool) {
        if self.len < MOST_PARAMS && joined {
            self.joined |= 1 << self.len;
        }
        self.len = (self.len + 1).min(MOST_PARAMS + 1);
    }

    /// Returns the parameter at `at`, or 0 when it is missing.
    pub(super) fn get(&self, at: usize) -> u16 {
        self.values.get(at).copied().unwrap_or(0)
    }

    /// Returns the parameter at `at` as a count, which is 1 when it is missing.
    pub(super) fn count(&self, at: usize) -> usize {
        usize::from(self.get(at).max(1))
    }

    /// Returns the parameters, each with those that colons join to it.
    pub(super) fn groups(&self) -> impl Iterator<Item = &[u16]> {
        let len = self.len.min(MOST_PARAMS);
        let mut start = 0;
        std::iter::from_fn(move || {
            if start >= len {
                return None;
            }
            let more = (start + 1..len).take_while(|at| self.joined >> at & 1 == 1);
            let end = start + 1 + more.count();
            let group = &self.values[start..end];
            start = end;
            Some(group)
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Text,
    Escape,
    Sequence,
    Command,
    /// A string whose content means nothing here.
    Ignored,
}

/// The parser. It starts in the middle of nothing.
#[derive(Default)]
pub(super) struct Parser {
    state: State,
    params: Params,
    /// The character between an escape and its last byte.
    intermediate: Option<u8>,
    command: Vec<u8>,
    too_long: bool,
    /// The start of a character whose other bytes are still to come.
    partial: [u8; 4],
    partial_len: usize,
}

impl Parser {
    /// Takes `bytes` and returns how many of them are done. It leaves some only
    /// when a sequence has to wait. Give it the same bytes again then.
    pub(super) fn advance(&mut self, bytes: &[u8], to: &mut impl Perform) -> usize {
        let mut at = 0;
        while at < bytes.len() {
            if self.state == State::Text {
                at += self.text(&bytes[at..], to);
                continue;
            }
            if self.state == State::Ignored || self.state == State::Command {
                let string = &bytes[at..];
                let end = string.iter().position(|byte| *byte < 0x20);
                let end = end.unwrap_or(string.len());
                if self.state == State::Command {
                    self.keep(&string[..end]);
                }
                at += end;
                if at == bytes.len() {
                    break;
                }
            }
            if self.step(bytes[at], to) == Flow::Wait {
                return at;
            }
            at += 1;
        }
        bytes.len()
    }

    /// Takes text up to the next control character and that character, and
    /// returns how many bytes it took.
    fn text(&mut self, bytes: &[u8], to: &mut impl Perform) -> usize {
        if self.partial_len > 0 {
            return self.finish(bytes[0], to);
        }
        let end = bytes
            .iter()
            .position(|byte| *byte < 0x20 || *byte == 0x7f)
            .unwrap_or(bytes.len());
        let mut rest = &bytes[..end];
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    to.print(text);
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    if let Ok(text) = std::str::from_utf8(valid)
                        && !text.is_empty()
                    {
                        to.print(text);
                    }
                    if error.error_len().is_none() && end == bytes.len() {
                        self.partial[..after.len()].copy_from_slice(after);
                        self.partial_len = after.len();
                        break;
                    }
                    to.print("\u{fffd}");
                    rest = &after[error.error_len().unwrap_or(after.len())..];
                }
            }
        }
        if end == bytes.len() {
            return end;
        }
        match bytes[end] {
            0x1b => self.start_escape(),
            0x7f => {}
            control => to.control(control),
        }
        end + 1
    }

    /// Adds `byte` to a character that has started, and returns whether it
    /// belongs to it, as a count of bytes.
    fn finish(&mut self, byte: u8, to: &mut impl Perform) -> usize {
        let len = self.partial_len;
        self.partial[len] = byte;
        match std::str::from_utf8(&self.partial[..=len]) {
            Ok(character) => {
                to.print(character);
                self.partial_len = 0;
                1
            }
            Err(error) if error.error_len().is_none() => {
                self.partial_len += 1;
                1
            }
            Err(_) => {
                to.print("\u{fffd}");
                self.partial_len = 0;
                0
            }
        }
    }

    fn keep(&mut self, bytes: &[u8]) {
        self.too_long |= self.command.len() + bytes.len() > MOST_COMMAND;
        if !self.too_long {
            self.command.extend_from_slice(bytes);
        }
    }

    fn start_escape(&mut self) {
        self.state = State::Escape;
        self.intermediate = None;
    }

    fn step(&mut self, byte: u8, to: &mut impl Perform) -> Flow {
        if matches!(byte, 0x18 | 0x1a) {
            self.state = State::Text;
            return Flow::Done;
        }
        match self.state {
            State::Text | State::Escape => self.step_escape(byte, to),
            State::Sequence => self.step_sequence(byte, to),
            State::Command => self.step_command(byte, to),
            State::Ignored => {
                if byte == 0x1b {
                    self.start_escape();
                }
                Flow::Done
            }
        }
    }

    fn step_escape(&mut self, byte: u8, to: &mut impl Perform) -> Flow {
        match (byte, self.intermediate) {
            (0x1b, _) => self.start_escape(),
            (0..0x20, _) => to.control(byte),
            (0x20..0x30, _) => self.intermediate = Some(byte),
            (b'[', None) => {
                self.params.clear();
                self.state = State::Sequence;
            }
            (b']', None) => {
                self.command.clear();
                self.too_long = false;
                self.state = State::Command;
            }
            (b'P' | b'X' | b'^' | b'_', None) => self.state = State::Ignored,
            (0x30..0x7f, intermediate) => {
                if to.escape(intermediate, byte) == Flow::Wait {
                    return Flow::Wait;
                }
                self.state = State::Text;
            }
            (0x7f, _) => {}
            _ => self.state = State::Text,
        }
        Flow::Done
    }

    fn step_sequence(&mut self, byte: u8, to: &mut impl Perform) -> Flow {
        let params = &mut self.params;
        match byte {
            0x1b => self.start_escape(),
            0..0x20 => to.control(byte),
            b'0'..=b'9' if params.intermediate.is_none() => params.digit(byte),
            b';' | b':' if params.intermediate.is_none() => params.next(byte == b':'),
            b'<'..=b'?' if params.len == 1 && params.values[0] == 0 && params.private.is_none() => {
                params.private = Some(byte);
            }
            0x20..0x30 if params.intermediate.is_none() => params.intermediate = Some(byte),
            0x20..0x40 => params.invalid = true,
            0x40..0x7f => {
                if !params.invalid && to.sequence(params, byte) == Flow::Wait {
                    return Flow::Wait;
                }
                self.state = State::Text;
            }
            0x7f => {}
            _ => self.state = State::Text,
        }
        Flow::Done
    }

    fn step_command(&mut self, byte: u8, to: &mut impl Perform) -> Flow {
        if !matches!(byte, 0x07 | 0x1b) {
            return Flow::Done;
        }
        if !self.too_long && to.command(&self.command, byte == 0x07) == Flow::Wait {
            return Flow::Wait;
        }
        match byte {
            0x1b => self.start_escape(),
            _ => self.state = State::Text,
        }
        Flow::Done
    }
}
