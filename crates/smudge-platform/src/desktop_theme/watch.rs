//! The files followed by one native window, including missing locations
//! and imports. Each edit replaces both the desktop origin and its watch set.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use smudge_core::App;

use super::Locations;

#[cfg(target_os = "linux")]
#[path = "watch_linux.rs"]
mod linux;

/// File identity for the focus check. A missing file still has a slot.
type Stamp = Option<(Option<SystemTime>, u64)>;

fn stamp(path: &Path) -> Stamp {
    let metadata = path.metadata().ok()?;
    Some((metadata.modified().ok(), metadata.len()))
}

/// Only the application thread reads sheets and applies them to the app.
pub(crate) struct DesktopTheme {
    locations: Locations,
    files: HashMap<PathBuf, Stamp>,
    #[cfg(target_os = "linux")]
    watcher: Option<linux::Watcher>,
}

impl DesktopTheme {
    /// Register every path before the first read so an edit during startup
    /// reaches the event loop too. Only the user's app receives these
    /// sheets, never the standalone devtools app.
    pub(crate) fn start(
        locations: Locations,
        app: &mut App,
        #[cfg(target_os = "linux")] wake: impl Fn() + Send + 'static,
    ) -> Self {
        let mut theme = Self {
            locations,
            files: HashMap::new(),
            #[cfg(target_os = "linux")]
            watcher: None,
        };
        if !theme.locations.is_empty() {
            #[cfg(target_os = "linux")]
            {
                theme.watcher = linux::Watcher::start(wake)
                    .map(Some)
                    .unwrap_or_else(|error| {
                        smudge_core::diagnostics::warn(&format!(
                            "cannot watch the desktop theme, checking on focus instead: {error}"
                        ));
                        None
                    });
            }
            theme.reload(app);
        }
        theme
    }

    /// Return whether a new load applied. An edit arriving while the window
    /// was busy can postpone an already queued reload.
    pub(crate) fn reload(&mut self, app: &mut App) -> bool {
        let mut apply = |track: &mut dyn FnMut(&Path)| {
            self.files.clear();
            self.locations.apply(app, |path| {
                self.files.entry(path.to_owned()).or_insert_with(|| {
                    track(path);
                    stamp(path)
                });
            });
        };
        #[cfg(target_os = "linux")]
        if let Some(watcher) = &self.watcher {
            return watcher.update(apply);
        }
        apply(&mut |_| {});
        true
    }

    /// Recheck location and import stamps on focus. Even a complete set of
    /// directory watches needs this, because an edit through another hard link
    /// touches no name in a watched directory.
    ///
    /// Return whether a new load applied. With a live watcher a change waits
    /// for the same quiet interval as a watched edit, so a save in progress is
    /// not read half written.
    pub(crate) fn focused(&mut self, app: &mut App) -> bool {
        if self.files.iter().all(|(path, old)| stamp(path) == *old) {
            return false;
        }
        #[cfg(target_os = "linux")]
        if self
            .watcher
            .as_ref()
            .is_some_and(linux::Watcher::report_edit)
        {
            return false;
        }
        self.reload(app)
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
