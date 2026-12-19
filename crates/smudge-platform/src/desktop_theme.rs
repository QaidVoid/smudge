//! Desktop themes override widget defaults without rearranging the app.
//!
//! Linux and the BSDs load `smudge/theme.css` below the XDG configuration
//! directories in reverse order, then below the user's configuration home.
//! Windows uses the roaming app data directory and macOS uses the user's
//! Library/Application Support directory. A nonempty `SMUDGE_THEME` selects
//! a single path relative to the startup directory, or disables the desktop
//! origin if set to `none`.
//!
//! Each file can import styles relative to its own directory. Replacing a
//! load also removes old rules for files that disappeared. Linux follows
//! edits live. Every native window also rechecks its files on focus. Web
//! apps use application sheets instead of a desktop theme.

mod files;
pub(crate) mod watch;

pub(crate) use files::Locations;

#[cfg(test)]
#[path = "desktop_theme_tests.rs"]
mod tests;
