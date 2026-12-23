//! Reading the directory of an APK, which is a ZIP file.
//!
//! The input is untrusted, so a malformed file gives an error and never a
//! panic.

/// One file of an archive.
#[derive(Debug, PartialEq)]
pub(crate) struct Entry<'a> {
    /// The path in the archive.
    pub name: String,
    /// Whether the archive holds the file as it is, and not compressed.
    pub stored: bool,
    /// Where the contents start in the archive.
    pub offset: usize,
    /// The contents as the archive holds them.
    pub data: &'a [u8],
}

/// Returns every file of the archive in `bytes`, as its directory lists them.
///
/// # Errors
///
/// Returns what is wrong with an archive that has no directory, or one that
/// points outside the archive.
pub(crate) fn entries(bytes: &[u8]) -> Result<Vec<Entry<'_>>, String> {
    let end = end(bytes).ok_or("the archive has no directory, or is cut off")?;
    let damaged = || String::from("the directory of the archive is damaged");
    let count = number::<2>(bytes, end + 10).ok_or_else(damaged)?;
    let mut at = number::<4>(bytes, end + 16).ok_or_else(damaged)?;
    let mut entries = Vec::new();
    for _ in 0..count {
        let (entry, next) = entry(bytes, at).ok_or_else(damaged)?;
        entries.push(entry);
        at = next;
    }
    Ok(entries)
}

/// Returns where the record starts that ends the archive. A comment of up to
/// 65,535 bytes can follow it, whose length it holds.
fn end(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(22)?;
    (last.saturating_sub(0xffff)..=last).rev().find(|&at| {
        starts(bytes, at, b"PK\x05\x06") && number::<2>(bytes, at + 20) == Some(last - at)
    })
}

/// Returns the entry whose record in the directory starts at `at`, and where
/// the next record starts.
fn entry(bytes: &[u8], at: usize) -> Option<(Entry<'_>, usize)> {
    let half = |place| number::<2>(bytes, place);
    if !starts(bytes, at, b"PK\x01\x02") {
        return None;
    }
    let local = number::<4>(bytes, at + 42)?;
    if !starts(bytes, local, b"PK\x03\x04") {
        return None;
    }
    let name = at + 46..at + 46 + half(at + 28)?;
    let offset = local + 30 + half(local + 26)? + half(local + 28)?;
    let size = number::<4>(bytes, at + 20)?;
    let entry = Entry {
        name: String::from_utf8_lossy(bytes.get(name.clone())?).into_owned(),
        stored: half(at + 10)? == 0,
        offset,
        data: bytes.get(offset..offset.checked_add(size)?)?,
    };
    Some((entry, name.end + half(at + 30)? + half(at + 32)?))
}

fn starts(bytes: &[u8], at: usize, mark: &[u8]) -> bool {
    bytes.get(at..).is_some_and(|rest| rest.starts_with(mark))
}

/// Returns the number of `N` bytes at `at`, the lowest byte first.
fn number<const N: usize>(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(N)?)?;
    let number = bytes
        .iter()
        .rev()
        .fold(0, |sum, &byte| sum << 8 | u64::from(byte));
    usize::try_from(number).ok()
}

#[cfg(test)]
#[path = "archive_tests.rs"]
pub(super) mod tests;
