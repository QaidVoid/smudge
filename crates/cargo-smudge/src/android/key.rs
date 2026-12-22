//! The key that signs builds for testing.
//!
//! Android installs only signed apps, and updates an app only with one
//! signed by the same key, so every build on a machine shares one key. Its
//! password is public by custom, so the file is kept private instead.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::tools::Tools;
use super::{lock, step};

/// The password of the debug key.
pub(super) const PASSWORD: &str = "android";

/// The path of the debug key, which the first call makes.
///
/// # Errors
///
/// Returns why the user's data directory is not known, or why the key
/// could not be made.
pub(super) fn debug(tools: &Tools) -> Result<PathBuf, String> {
    let dir = data_dir()
        .ok_or("the user's data directory, which keeps the debug key, is not known")?
        .join("cargo-smudge");
    let key = dir.join("debug.keystore");
    if key.exists() {
        return Ok(key);
    }
    private_dir(&dir, true)?;
    restrict(&dir, 0o700)?;
    let _lock = lock(&dir.join("debug.lock"))?;
    if key.exists() {
        return Ok(key);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let own = dir.join(format!("new-{}-{}", std::process::id(), now.as_nanos()));
    private_dir(&own, false)?;
    let made = make(tools, &own.join("debug.keystore"), &key);
    let _ = std::fs::remove_dir_all(&own);
    made.map(|()| key)
}

/// Makes a key at `own`, where no other process writes, and moves it to
/// `key`.
///
/// # Errors
///
/// Returns why the key could not be made or moved.
fn make(tools: &Tools, own: &Path, key: &Path) -> Result<(), String> {
    step(
        "keytool",
        tools
            .java("keytool")
            .args(["-genkeypair", "-storetype", "PKCS12", "-keystore"])
            .arg(own)
            .args(["-storepass", PASSWORD, "-alias", "debug"])
            .args(["-keyalg", "RSA", "-keysize", "2048"])
            .args(["-validity", "10000", "-dname", "CN=Smudge debug"]),
    )?;
    restrict(own, 0o600)?;
    std::fs::rename(own, key).map_err(|error| format!("{}: {error}", key.display()))
}

/// Adds to `reason`, why an APK could not be signed, what to do when `key`
/// is damaged.
pub(super) fn explain(tools: &Tools, key: &Path, reason: String) -> String {
    let mut check = tools.java("keytool");
    check
        .args(["-list", "-storepass", PASSWORD, "-keystore"])
        .arg(key);
    if step("keytool", &mut check).is_ok() {
        return reason;
    }
    format!(
        "{reason}\nThe debug key {} is damaged. Put a copy of it back, or remove it, and the \
         next build makes a new one. A device takes an app signed with a new key only after \
         the installed one was removed, together with its data",
        key.display()
    )
}

/// Makes the directory at `path`, which only the user can read from the
/// start, and the ones above it when `parents` is set.
///
/// # Errors
///
/// Returns why it could not be made. Without `parents`, that includes a
/// directory that is already there.
fn private_dir(path: &Path, parents: bool) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(parents);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(path)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The directory the platform keeps a user's application data in.
fn data_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    }
    let home = std::env::home_dir();
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Application Support"));
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(home?.join(".local/share")))
}

/// Gives the file or directory at `path` the permissions `mode`.
///
/// # Errors
///
/// Returns why they could not be set.
#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Does nothing, because a user's application data is already private here.
#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}
