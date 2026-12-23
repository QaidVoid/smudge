//! A strip that lists the windows of other apps, which Smudge itself does not
//! know, and activates them. With `--window` and a title it is an app with that
//! window instead.

#[cfg(target_os = "linux")]
mod strip;
#[cfg(target_os = "linux")]
mod windows;

#[cfg(target_os = "linux")]
fn main() -> Result<(), smudge::prelude::PlatformError> {
    strip::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {}
