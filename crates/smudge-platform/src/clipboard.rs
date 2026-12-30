//! The system clipboard.
//!
//! The window installs one on every app it opens, so cut, copy and paste
//! reach the operating system's clipboard without the app doing anything.
//! On a Wayland session whose compositor offers a data-control protocol, the
//! clipboard talks to the compositor directly. Other Wayland windows use
//! their core data device. Where the windowing library opens the windows, which it
//! does everywhere but on Linux, arboard comes next. A window without any of them
//! uses the app's in-memory clipboard, which keeps the keys working inside the app.

#[cfg(all(
    feature = "wayland",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
mod wayland;

#[cfg(all(
    feature = "wayland",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
pub(crate) use wayland::{
    Asked, BestMime, Slot, finish_sends, flush_within, read_image_later, read_later,
    read_to_end_with, serve, serve_as,
};

#[cfg(target_os = "macos")]
use arboard::SetExtApple as _;
#[cfg(all(
    unix,
    not(any(target_os = "linux", target_os = "macos", target_os = "ios"))
))]
use arboard::SetExtLinux as _;
#[cfg(windows)]
use arboard::SetExtWindows as _;
use smudge_core::clipboard::Clipboard;

/// Opens the first available system clipboard, or returns none for app memory.
pub(crate) fn open(
    core: impl FnOnce() -> Option<Box<dyn Clipboard>>,
) -> Option<Box<dyn Clipboard>> {
    first_available(open_data_control, core, || {
        #[cfg(any(target_os = "ios", target_os = "linux"))]
        return None;
        #[cfg(not(any(target_os = "ios", target_os = "linux")))]
        Some(Box::new(ArboardClipboard {
            inner: arboard::Clipboard::new().ok()?,
        }) as Box<dyn Clipboard>)
    })
}

/// Selects backends lazily: no fallback starts if a higher priority is available.
fn first_available<T>(
    data_control: impl FnOnce() -> Option<T>,
    core: impl FnOnce() -> Option<T>,
    arboard: impl FnOnce() -> Option<T>,
) -> Option<T> {
    data_control().or_else(core).or_else(arboard)
}

/// Opens the compositor's standalone data-control route, when available.
fn open_data_control() -> Option<Box<dyn Clipboard>> {
    #[cfg(all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    if let Some(clipboard) = wayland::WaylandClipboard::new() {
        return Some(Box::new(clipboard));
    }
    None
}

/// The operating system's clipboard, reached through arboard.
#[cfg(not(any(target_os = "ios", target_os = "linux")))]
struct ArboardClipboard {
    /// The arboard clipboard, which talks to the platform.
    inner: arboard::Clipboard,
}

#[cfg(not(any(target_os = "ios", target_os = "linux")))]
impl Clipboard for ArboardClipboard {
    fn get(&mut self) -> Option<String> {
        // A read can fail while another application owns the clipboard, or
        // when what is on it is not text, which is nothing to paste.
        self.inner.get_text().ok()
    }

    fn set(&mut self, text: String) {
        // A write can fail while another application owns the clipboard,
        // which drops this write rather than the user's text.
        self.try_set(text);
    }

    fn try_set(&mut self, text: String) -> bool {
        self.inner.set_text(text).is_ok()
    }

    fn try_set_sensitive(&mut self, text: String) -> bool {
        let set = self.inner.set();
        #[cfg(windows)]
        let set = set.exclude_from_monitoring();
        #[cfg(not(windows))]
        let set = set.exclude_from_history();
        set.text(text).is_ok()
    }

    fn try_set_sensitive_for_cut(&mut self, text: String) -> bool {
        self.try_set_sensitive(text)
    }
}

#[cfg(test)]
mod tests {
    use super::first_available;

    #[test]
    fn clipboard_routes_are_lazy_and_in_preference_order() {
        assert_eq!(
            first_available(
                || Some(1),
                || panic!("core ran first"),
                || panic!("arboard ran first")
            ),
            Some(1)
        );
        assert_eq!(
            first_available(|| None, || Some(2), || panic!("arboard ran first")),
            Some(2)
        );
        assert_eq!(first_available(|| None, || None, || Some(3)), Some(3));
        assert_eq!(first_available::<u8>(|| None, || None, || None), None);
    }
}
