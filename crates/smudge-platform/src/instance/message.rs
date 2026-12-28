//! The message with which a start tells what it was started with.
//!
//! It is the length of the rest in four bytes and then the rest: the version, the token,
//! the working directory, and the number of arguments with each of them. Numbers are
//! big-endian, and a text or a path has its length before it. The bytes come from
//! another process, which can be an older or a newer build of the app.

use std::ffi::{OsStr, OsString};
use std::io;

use smudge_core::app::Activation;

/// The most bytes after the length.
pub(super) const MAX_LENGTH: usize = 1024 * 1024;

/// The most bytes of a token. Compositors give short ones, and one that did not fit a
/// request would end the connection.
pub(super) const MAX_TOKEN: usize = 1024;

/// The version of the format.
const VERSION: u8 = 1;

/// Writes `start` with its length before it.
///
/// Fails when it is longer than a primary process takes.
pub(super) fn encode(start: &Activation) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; 4];
    bytes.push(VERSION);
    let token = start.token.as_ref().map(|token| token.as_bytes().to_vec());
    let cwd = start.cwd.as_ref().map(|cwd| to_bytes(cwd.as_os_str()));
    for field in [token, cwd] {
        bytes.push(field.is_some().into());
        if let Some(field) = field {
            push(&mut bytes, &field);
        }
    }
    bytes.extend((start.args.len() as u32).to_be_bytes());
    for argument in &start.args {
        push(&mut bytes, &to_bytes(argument));
    }
    let length = bytes.len() - 4;
    if length > MAX_LENGTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the arguments are too long to forward",
        ));
    }
    bytes[..4].copy_from_slice(&(length as u32).to_be_bytes());
    Ok(bytes)
}

fn push(bytes: &mut Vec<u8>, field: &[u8]) {
    bytes.extend((field.len() as u32).to_be_bytes());
    bytes.extend(field);
}

/// Reads what [`encode`] wrote after the length. Returns `None` for anything else, also
/// when bytes are left over.
pub(super) fn decode(mut bytes: &[u8]) -> Option<Activation> {
    if take(&mut bytes, 1)? != [VERSION] {
        return None;
    }
    let token = optional(&mut bytes)?;
    if token.is_some_and(|token| token.len() > MAX_TOKEN) {
        return None;
    }
    let cwd = optional(&mut bytes)?;
    let count = number(&mut bytes)?;
    let mut start = Activation::new([]);
    for _ in 0..count {
        start.args.push(from_bytes(field(&mut bytes)?)?);
    }
    if !bytes.is_empty() {
        return None;
    }
    if let Some(token) = token {
        start.token = Some(String::from_utf8(token.to_vec()).ok()?);
    }
    if let Some(cwd) = cwd {
        start.cwd = Some(from_bytes(cwd)?.into());
    }
    Some(start)
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (taken, left) = bytes.split_at_checked(length)?;
    *bytes = left;
    Some(taken)
}

fn number(bytes: &mut &[u8]) -> Option<usize> {
    let number = take(bytes, 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(number) as usize)
}

fn field<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = number(bytes)?;
    take(bytes, length)
}

/// Reads a field that can be missing, which is the inner option.
fn optional<'a>(bytes: &mut &'a [u8]) -> Option<Option<&'a [u8]>> {
    match take(bytes, 1)? {
        [0] => Some(None),
        [1] => field(bytes).map(Some),
        _ => None,
    }
}

#[cfg(unix)]
fn to_bytes(text: &OsStr) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(text).to_vec()
}

#[cfg(unix)]
fn from_bytes(bytes: &[u8]) -> Option<OsString> {
    Some(std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec()))
}

#[cfg(windows)]
fn to_bytes(text: &OsStr) -> Vec<u8> {
    let units = std::os::windows::ffi::OsStrExt::encode_wide(text);
    units.flat_map(u16::to_be_bytes).collect()
}

#[cfg(windows)]
fn from_bytes(bytes: &[u8]) -> Option<OsString> {
    let (units, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    let units: Vec<u16> = units.iter().copied().map(u16::from_be_bytes).collect();
    Some(std::os::windows::ffi::OsStringExt::from_wide(&units))
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
