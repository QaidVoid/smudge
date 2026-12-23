//! The key that signs what other people get.
//!
//! The person makes this key and keeps it. The command only reads it, and
//! hands its password to a tool through the tool's standard input, because
//! every user of a machine can read the arguments of a process.

#[cfg(unix)]
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::tools::Tools;
use super::{Format, place, step_with, write};

/// The environment variable that holds the path of the key.
pub(super) const KEY: &str = "SMUDGE_ANDROID_KEY";

/// The environment variable that holds the password of the key.
pub(super) const PASSWORD: &str = "SMUDGE_ANDROID_KEY_PASSWORD";

/// The names in the certificates of debug keys, whose password is public.
const DEBUG: [&str; 2] = ["CN=Smudge debug", "CN=Android Debug"];

/// An archive that holds nothing.
const EMPTY: &str = "PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

/// The day after the one that Google Play wants the certificate of a key to
/// outlive, 22 October 2033, in seconds since 1970.
const LASTS: i64 = days(2033, 10, 23) * 86400;

/// A key that was opened once, so the password of its file is right.
pub(super) struct ReleaseKey {
    /// The file that holds the key.
    pub(super) path: PathBuf,
    /// The name of the key in that file.
    pub(super) alias: String,
    /// The password of the file and of the key.
    pub(super) password: String,
    /// The SHA-256 fingerprint of its certificate, as [`fingerprint`] writes
    /// it.
    certificate: String,
}

impl ReleaseKey {
    /// Opens the key that the environment names, for a release in `format`
    /// of the project that lies in the folders `project`, whose build writes to
    /// the folders `built`.
    ///
    /// # Errors
    ///
    /// Returns what is missing, or why the key cannot sign a release.
    pub(super) fn find(
        tools: &Tools,
        project: &[&Path],
        built: &[&Path],
        format: Format,
    ) -> Result<ReleaseKey, String> {
        let named = std::env::var_os(KEY)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                format!(
                    "a release needs a key of your own. Make one with `keytool -genkeypair \
                     -keystore PATH -alias release -keyalg RSA -keysize 4096 -validity 10000`, \
                     outside of the project, keep a copy of it in a safe place, and set {KEY} \
                     to its path"
                )
            })?;
        let path = place::check(&named, project, built)?;
        if let Some(lost) = tools.lacks("jarsigner") {
            return Err(format!(
                "a release needs jarsigner, which a JDK has, and {} is not there. Install a \
                 whole JDK, version 17 or later, and set JAVA_HOME to its directory",
                lost.display()
            ));
        }
        let password = password(&path)?;
        let mut list = tools.java("keytool");
        list.args(["-J-Duser.language=en", "-J-Duser.timezone=UTC"])
            .args(["-list", "-v", "-keystore"])
            .arg(&path);
        let list = step_with("keytool", &mut list, Some(&password)).map_err(|reason| {
            format!(
                "the release key {} does not open: {}",
                path.display(),
                closed(&reason)
            )
        })?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| now.as_secs() as i64);
        let (alias, certificate) = read(&list, format, now)
            .map_err(|reason| format!("the release key {}: {reason}", path.display()))?;
        if alias.starts_with('-') {
            return Err(format!(
                "the key in {} has the name {alias}, which jarsigner takes for an option. Give \
                 it another one with `keytool -changealias -keystore PATH -alias {alias} \
                 -destalias release`",
                path.display()
            ));
        }
        Ok(ReleaseKey {
            path,
            alias,
            password,
            certificate,
        })
    }

    /// Signs an empty archive in the directory `work`, so a key that cannot
    /// sign is known before the build.
    ///
    /// # Errors
    ///
    /// Returns why it cannot sign.
    pub(super) fn try_out(&self, tools: &Tools, work: &Path) -> Result<(), String> {
        let empty = work.join("empty.zip");
        write(&empty, EMPTY)?;
        self.sign(tools, &empty, &work.join("tried.zip"))
            .map_err(|reason| {
                if reason.contains("enter key ") {
                    return format!(
                        "the key in {} has a password of its own, and a release needs one that \
                         is the same as the password of the file. Give it that one with `keytool \
                         -keypasswd -keystore PATH -alias {}`",
                        self.path.display(),
                        self.alias
                    );
                }
                format!(
                    "the release key {} cannot sign. {reason}",
                    self.path.display()
                )
            })
    }

    /// Signs the archive `from` and writes it to `to`.
    ///
    /// # Errors
    ///
    /// Returns what `jarsigner` said.
    pub(super) fn sign(&self, tools: &Tools, from: &Path, to: &Path) -> Result<(), String> {
        let mut sign = tools.java("jarsigner");
        sign.args(["-J-Duser.language=en", "-keystore"])
            .arg(&self.path)
            .arg("-signedjar");
        sign.arg(to).arg(from).arg(&self.alias);
        step_with("jarsigner", &mut sign, Some(&self.password)).map(drop)
    }

    /// Checks that this key, and no other, made the signature that a tool
    /// tells about in `found`.
    ///
    /// # Errors
    ///
    /// Returns that somebody else signed, too, or instead.
    pub(super) fn made(&self, found: &str) -> Result<(), String> {
        let mut signers = found
            .split("Signer #")
            .skip(1)
            .filter_map(|signer| signer.lines().find_map(fingerprint))
            .peekable();
        let is_signed = signers.peek().is_some();
        if is_signed && signers.all(|signer| signer == self.certificate) {
            return Ok(());
        }
        Err(format!(
            "the release is not signed with the key that was opened before the build, so {} \
             changed meanwhile, or something else signed",
            self.path.display()
        ))
    }
}

/// Returns the password from the environment, or asks for it when the
/// command runs in a terminal.
///
/// # Errors
///
/// Returns that there is none, or that it cannot be one.
fn password(key: &Path) -> Result<String, String> {
    let password = match std::env::var(PASSWORD) {
        Ok(password) if !password.is_empty() => password,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(format!("{PASSWORD} holds what is no text"));
        }
        _ => ask(key)?,
    };
    if password.contains(['\n', '\r']) {
        return Err(String::from("a password of a key has no line break"));
    }
    Ok(password)
}

/// Asks for the password of `key` in the terminal.
///
/// # Errors
///
/// Returns that none was given, or that there is no terminal.
#[cfg(unix)]
fn ask(key: &Path) -> Result<String, String> {
    if !std::io::stdin().is_terminal() {
        return Err(format!(
            "the release key needs its password. Set {PASSWORD}, or run this in a terminal, \
             which asks for it"
        ));
    }
    match super::terminal::secret(&format!("password of {}: ", key.display())) {
        Ok(password) if !password.is_empty() => Ok(password),
        Ok(_) => Err(String::from("no password was given")),
        Err(error) => Err(format!("no password was given: {error}")),
    }
}

/// Returns how to give the password, because nothing asks for it here.
#[cfg(not(unix))]
fn ask(_key: &Path) -> Result<String, String> {
    Err(format!(
        "the release key needs its password. Set {PASSWORD}"
    ))
}

/// Why a file did not open, from what `keytool` said, without the places in
/// its own code.
fn closed(said: &str) -> &str {
    if said.contains(" was incorrect") {
        return "the password is wrong";
    }
    said.split_once("keytool error: ")
        .and_then(|(_, error)| error.lines().next())
        .unwrap_or(said)
}

/// Returns the name of the one key in `list`, which `keytool` wrote, and the
/// fingerprint of its certificate, when it can sign a release in `format` at
/// the time `now`, in seconds since 1970.
///
/// # Errors
///
/// Returns that there is not exactly one key, or why it cannot sign.
fn read(list: &str, format: Format, now: i64) -> Result<(String, String), String> {
    let mut entries: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in list.lines() {
        if let Some(alias) = line.strip_prefix("Alias name: ") {
            entries.push((alias, Vec::new()));
        } else if let Some((_, lines)) = entries.last_mut() {
            lines.push(line);
        }
    }
    let is = |lines: &[&str], kind: &str| lines.contains(&&*format!("Entry type: {kind}"));
    entries.retain(|(_, lines)| is(lines, "PrivateKeyEntry") || is(lines, "SecretKeyEntry"));
    let (alias, lines) = match &entries[..] {
        [(alias, lines)] if is(lines, "PrivateKeyEntry") => (*alias, lines),
        [] | [_] => return Err(String::from("the file holds no key that signs")),
        _ => {
            return Err(format!(
                "the file holds {} keys, and a release needs a file with one",
                entries.len()
            ));
        }
    };

    let own = || {
        let lines = lines.iter().skip_while(|line| **line != "Certificate[1]:");
        lines.take_while(|line| **line != "Certificate[2]:")
    };
    let says = |name: &str| {
        own()
            .find_map(|line| line.trim_start().strip_prefix(name))
            .ok_or_else(|| format!("keytool does not tell the {name:?} of its certificate"))
    };
    if says("Owner: ")?
        .split(", ")
        .any(|name| DEBUG.contains(&name))
    {
        return Err(String::from(
            "this is a debug key, which everybody can sign with. A release needs a key of your \
             own",
        ));
    }
    let dates = says("Valid from: ")?;
    let (start, end) = dates.split_once(" until: ").unwrap_or((dates, ""));
    let time = |date| seconds(date).ok_or_else(|| format!("the date {date:?} is not readable"));
    let (from, until) = (time(start)?, time(end)?);
    if now < from {
        return Err(format!(
            "its certificate is valid from {start}, which is still to come"
        ));
    }
    if until <= now {
        return Err(format!(
            "its certificate is valid until {end}, which is over"
        ));
    }
    if format == Format::Bundle {
        let kind = says("Subject Public Key Algorithm: ")?;
        let is_strong = kind
            .split_once("-bit RSA key")
            .and_then(|(bits, _)| bits.parse().ok())
            .is_some_and(|bits: u32| bits >= 2048);
        if !is_strong {
            return Err(format!(
                "Google Play takes a bundle only from an RSA key of 2048 bits or more, and this \
                 is a {kind}"
            ));
        }
        if until < LASTS {
            return Err(format!(
                "Google Play takes a bundle only from a key whose certificate is valid past 22 \
                 October 2033, and this one ends on {end}"
            ));
        }
    }
    let certificate = own().find_map(|line| fingerprint(line));
    let certificate = certificate.ok_or("keytool does not tell the fingerprint of its key")?;
    Ok((String::from(alias), certificate))
}

/// Returns the SHA-256 fingerprint in `line` of `keytool` or `apksigner`, in
/// one way of writing for both.
fn fingerprint(line: &str) -> Option<String> {
    let line = line.trim_start_matches(|part: char| part.is_whitespace() || part.is_ascii_digit());
    let print = line
        .strip_prefix("SHA256: ")
        .or_else(|| line.strip_prefix("certificate SHA-256 digest: "))?;
    Some(print.trim().replace(':', "").to_lowercase())
}

/// Returns the seconds since 1970 of a date as Java writes it for the time
/// zone UTC, such as `Sun May 10 15:26:01 UTC 2054`.
fn seconds(date: &str) -> Option<i64> {
    let parts: Vec<&str> = date.split_whitespace().collect();
    let [_, month, day, time, "UTC", year] = parts[..] else {
        return None;
    };
    let month = "JanFebMarAprMayJunJulAugSepOctNovDec".find(month)? / 3 + 1;
    let mut clock = 0;
    for part in time.split(':') {
        clock = clock * 60 + part.parse::<i64>().ok()?;
    }
    Some(days(year.parse().ok()?, month as i64, day.parse().ok()?) * 86400 + clock)
}

/// Returns the days from the first of January 1970 to a date after it.
const fn days(year: i64, month: i64, day: i64) -> i64 {
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 719469
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;
