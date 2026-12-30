//! The `file` URIs by which apps name files to each other.

use std::path::PathBuf;

/// Returns the path that `uri` names, whose escapes are decoded.
///
/// One that is no `file` URI, that names a file on another machine, or whose path
/// has a NUL byte yields `None`. On Windows a file of another machine has a path
/// too.
pub(crate) fn path_of(uri: impl AsRef<[u8]>) -> Option<PathBuf> {
    let rest = uri.as_ref().strip_prefix(b"file://")?;
    #[cfg(windows)]
    return windows_path(rest).map(PathBuf::from);
    #[cfg(unix)]
    return unix_path(rest);
}

/// Returns the Unix path for what follows the two slashes of a `file` URI.
#[cfg(unix)]
fn unix_path(rest: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;

    // A URI with no authority names a file of this machine, and so
    // does one whose authority is exactly `localhost`. An authority
    // of another machine names a file this app cannot open.
    let path = match rest.strip_prefix(b"localhost") {
        Some(path) if path.starts_with(b"/") => path,
        None if rest.starts_with(b"/") => rest,
        _ => return None,
    };
    let path = percent_decode(path);
    (!path.contains(&0)).then(|| std::ffi::OsString::from_vec(path).into())
}

/// Returns the Windows path for what follows the two slashes of a `file` URI.
#[cfg(any(windows, test))]
fn windows_path(rest: &[u8]) -> Option<String> {
    let path = String::from_utf8(percent_decode(rest)).ok()?;
    if path.contains('\0') {
        return None;
    }
    let path = path.replace('/', "\\");
    let path = match path.strip_prefix("localhost") {
        Some(local) if local.starts_with('\\') => local,
        _ => path.as_str(),
    };
    let Some(local) = path.strip_prefix('\\') else {
        return path.contains('\\').then(|| format!("\\\\{path}"));
    };
    let has_drive =
        matches!(local.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic());
    has_drive.then(|| String::from(local))
}

/// Decodes the percent escapes of a URI into bytes.
///
/// A byte sequence that is not a valid escape stays as it is, so a list
/// that is not quite a list still yields what it can.
fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                decoded.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    decoded
}

/// Returns the URI of the file at `path`, whose bytes need not be UTF-8.
pub(crate) fn uri_of(path: &std::path::Path) -> String {
    #[cfg(windows)]
    return windows_uri(&path.to_string_lossy());
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let mut uri = String::from("file://");
        escape(&mut uri, path.as_os_str().as_bytes(), b"/-._~");
        uri
    }
}

/// Returns the URI of an absolute Windows path, also of one in its long form.
#[cfg(any(windows, test))]
fn windows_uri(path: &str) -> String {
    let path = path.replace('\\', "/");
    let (start, path) = match (path.strip_prefix("//?/UNC/"), path.strip_prefix("//?/")) {
        (Some(shared), _) => ("file://", shared),
        (_, Some(local)) => ("file:///", local),
        _ => match path.strip_prefix("//") {
            Some(shared) => ("file://", shared),
            None => ("file:///", path.as_str()),
        },
    };
    let mut uri = String::from(start);
    escape(&mut uri, path.as_bytes(), b"/-._~:");
    uri
}

/// Appends `bytes` to `uri`, with an escape for each that is neither a letter nor a
/// digit nor one to `keep`.
fn escape(uri: &mut String, bytes: &[u8], keep: &[u8]) {
    use std::fmt::Write as _;

    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || keep.contains(&byte) {
            uri.push(byte.into());
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
}

#[cfg(test)]
#[path = "file_uri_tests.rs"]
mod tests;
