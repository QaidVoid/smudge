//! What goes to the program: keys, pastes, the mouse and replies.

use std::collections::VecDeque;
use std::fmt::Write;

use smudge_core::input::{Key, KeyEvent, Modifiers};

use super::emulator::{Modes, Mouse};

/// The most bytes that wait for the program, apart from one large paste.
pub(super) const CAPACITY: usize = 64 * 1024;

/// A paste that is larger than the room of the queue.
struct Paste {
    bytes: Vec<u8>,
    /// How many of its bytes the app has.
    done: usize,
    /// How many bytes of the queue go before it.
    after: usize,
}

/// The bytes that wait for the program, in order.
#[derive(Default)]
pub(super) struct Outbox {
    queue: VecDeque<u8>,
    paste: Option<Paste>,
}

impl Outbox {
    pub(super) fn is_empty(&self) -> bool {
        self.queue.is_empty() && self.paste.is_none()
    }

    /// Adds all of `bytes`, or nothing when there is no room for them.
    pub(super) fn push(&mut self, bytes: &[u8]) -> bool {
        let fits = self.queue.len() + bytes.len() <= CAPACITY;
        if fits {
            self.queue.extend(bytes);
        }
        fits
    }

    /// Adds a paste of any size. Only one that is larger than the room can wait.
    pub(super) fn paste(&mut self, bytes: Vec<u8>) -> bool {
        if self.push(&bytes) {
            return true;
        }
        if self.paste.is_some() {
            return false;
        }
        self.paste = Some(Paste {
            bytes,
            done: 0,
            after: self.queue.len(),
        });
        true
    }

    /// Moves the next bytes to `to`, at most [`CAPACITY`] of them.
    pub(super) fn take(&mut self, to: &mut Vec<u8>) {
        let mut room = CAPACITY;
        if let Some(paste) = &mut self.paste {
            let before = paste.after.min(room);
            to.extend(self.queue.drain(..before));
            paste.after -= before;
            room -= before;
            if paste.after > 0 {
                return;
            }
            let rest = &paste.bytes[paste.done..];
            let piece = rest.len().min(room);
            to.extend_from_slice(&rest[..piece]);
            paste.done += piece;
            room -= piece;
            if paste.done < paste.bytes.len() {
                return;
            }
            self.paste = None;
        }
        let rest = self.queue.len().min(room);
        to.extend(self.queue.drain(..rest));
    }

    /// Returns the bytes that wait.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        let paste = self.paste.as_ref();
        self.queue.len() + paste.map_or(0, |paste| paste.bytes.len() - paste.done)
    }
}

/// Returns `text` as a program gets it when it is pasted. Control characters go,
/// so that a text cannot press keys or end the brackets around it.
pub(super) fn pasted(text: &str, modes: &Modes) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 12);
    if modes.bracketed {
        bytes.extend_from_slice(b"\x1b[200~");
    }
    let mut returned = false;
    for character in text.chars() {
        match character {
            '\n' if returned => {}
            '\n' | '\r' => bytes.push(b'\r'),
            '\t' => bytes.push(b'\t'),
            character if character.is_control() => {}
            character => {
                bytes.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
        returned = character == '\r';
    }
    if modes.bracketed {
        bytes.extend_from_slice(b"\x1b[201~");
    }
    bytes
}

/// Writes the bytes of a key to `to`, and nothing for a key without any.
pub(super) fn key(event: &KeyEvent, modes: &Modes, to: &mut String) {
    let Modifiers {
        shift,
        control,
        alt,
        meta,
    } = event.modifiers;
    if meta {
        return;
    }
    let held = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(control);
    let letter = |to: &mut String, letter: char, application: bool| {
        if held > 1 {
            _ = write!(to, "\x1b[1;{held}{letter}");
        } else {
            to.push_str(if application { "\x1bO" } else { "\x1b[" });
            to.push(letter);
        }
    };
    let number = |to: &mut String, number: u8| {
        _ = if held > 1 {
            write!(to, "\x1b[{number};{held}~")
        } else {
            write!(to, "\x1b[{number}~")
        };
    };
    let typed = |to: &mut String, text: &str| {
        if alt {
            to.push('\x1b');
        }
        to.push_str(text);
    };
    match &event.key {
        Key::ArrowUp => letter(to, 'A', modes.cursor_keys),
        Key::ArrowDown => letter(to, 'B', modes.cursor_keys),
        Key::ArrowRight => letter(to, 'C', modes.cursor_keys),
        Key::ArrowLeft => letter(to, 'D', modes.cursor_keys),
        Key::End => letter(to, 'F', modes.cursor_keys),
        Key::Home => letter(to, 'H', modes.cursor_keys),
        Key::Delete => number(to, 3),
        Key::PageUp => number(to, 5),
        Key::PageDown => number(to, 6),
        Key::Function(at @ 1..=4) => letter(to, char::from(b'O' + at), true),
        Key::Function(at @ 5..=20) => {
            const NUMBERS: [u8; 16] = [
                15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34,
            ];
            number(to, NUMBERS[usize::from(at - 5)]);
        }
        Key::Enter => typed(to, if modes.line_feed { "\r\n" } else { "\r" }),
        Key::Tab if shift => to.push_str("\x1b[Z"),
        Key::Tab => typed(to, "\t"),
        Key::Escape => typed(to, "\x1b"),
        Key::Backspace => typed(to, if control { "\x08" } else { "\x7f" }),
        Key::Space => typed(to, if control { "\0" } else { " " }),
        Key::Character(character) => {
            let text = event.text.as_deref().unwrap_or(character);
            let shown = !text.is_empty() && !text.contains(char::is_control);
            // A key that gives another character with both held is typed that way
            // on many keyboards. On a Mac the option key alone does the same.
            let composed = shown
                && (control && alt && !text.eq_ignore_ascii_case(character)
                    || cfg!(target_os = "macos") && alt && !control);
            if composed {
                to.push_str(text);
            } else if control {
                if let Some(code) = control_code(character) {
                    typed(to, code.encode_utf8(&mut [0; 4]));
                }
            } else if shown {
                typed(to, text);
            }
        }
        _ => {}
    }
}

/// Returns the control character that a key gives with Control.
fn control_code(key: &str) -> Option<char> {
    let &[byte] = key.as_bytes() else {
        return None;
    };
    Some(char::from(match byte.to_ascii_lowercase() {
        letter @ b'a'..=b'z' => letter - b'a' + 1,
        b'@' | b'2' | b' ' => 0,
        b'[' | b'3' => 0x1b,
        b'\\' | b'4' => 0x1c,
        b']' | b'5' => 0x1d,
        b'^' | b'6' => 0x1e,
        b'_' | b'7' | b'/' | b'-' => 0x1f,
        b'?' | b'8' => 0x7f,
        _ => return None,
    }))
}

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MouseAct {
    Press,
    Release,
    Move,
}

/// Returns the bytes for what the mouse did at a cell, or nothing if the program
/// did not ask for it. `button` is 0 to 2, or 64 and more for the wheel.
pub(super) fn mouse(
    modes: &Modes,
    act: MouseAct,
    button: Option<u8>,
    held: Modifiers,
    (column, row): (usize, usize),
) -> Vec<u8> {
    let wanted = match act {
        MouseAct::Press => modes.mouse > Mouse::None,
        MouseAct::Release => modes.mouse > Mouse::Presses,
        MouseAct::Move if button.is_some() => modes.mouse >= Mouse::Drags,
        MouseAct::Move => modes.mouse == Mouse::Moves,
    };
    if !wanted {
        return Vec::new();
    }
    let mut code = button.unwrap_or(3);
    if modes.mouse > Mouse::Presses {
        code += 4 * u8::from(held.shift) + 8 * u8::from(held.alt) + 16 * u8::from(held.control);
    }
    if act == MouseAct::Move {
        code += 32;
    }
    let (column, row) = (column + 1, row + 1);
    if modes.mouse_sgr {
        let end = if act == MouseAct::Release { 'm' } else { 'M' };
        return format!("\x1b[<{code};{column};{row}{end}").into_bytes();
    }
    if act == MouseAct::Release {
        code |= 3;
    }
    let place = |at: usize| u8::try_from(at + 32).ok();
    match (place(column), place(row)) {
        (Some(column), Some(row)) => vec![0x1b, b'[', b'M', code + 32, column, row],
        _ => Vec::new(),
    }
}
