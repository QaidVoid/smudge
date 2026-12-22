//! What the run loop and a window system tell each other.

pub(crate) mod winit;

/// The user event the run loop carries.
///
/// Every build carries the wake, which a message from another thread posts to
/// ask for the frame that applies it. With the `a11y` feature the
/// accessibility adapter sends its events through the same loop, and with
/// the `hot-reload` feature on Linux the hot reload receiver does.
pub(crate) enum PlatformEvent {
    /// A message waits for the app: ask for a frame when the app has work
    /// only a frame can finish.
    Wake,
    /// Theme files have been quiet for 50 ms after an edit.
    #[cfg(target_os = "linux")]
    DesktopThemeChanged,
    /// Selection or drag events are ready on the window's Wayland queue,
    /// so run the loop's about-to-wait even if winit's queue heard nothing.
    #[cfg(all(
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    WaylandDataDevice,
    /// A patch arrived: apply it, remount the root through the patched view
    /// and redraw, then answer the builder.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    HotPatch(crate::hot::Patch),
    /// The patch builder started a patch, or could not build one: show it
    /// in the devtools.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    HotBuild(crate::hot::Build),
    /// An event from the accessibility adapter: a request for the initial
    /// tree, an action a user ran in an assistive tool, or a notice that the
    /// platform stopped reading the tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    A11y(usize, accesskit_winit::Event),
    /// The portal reported its initial appearance or a later change.
    #[cfg(all(
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    AppearanceChanged(crate::color_scheme::Appearance),
    /// The browser can have a different accent after focus or visibility returns.
    #[cfg(target_arch = "wasm32")]
    RefreshAccent,
    /// The page's contrast media query changed.
    #[cfg(target_arch = "wasm32")]
    ContrastChanged(bool),
    /// The system's reduced-motion setting changed, or the watcher learned
    /// the one it holds: hand it to the app.
    #[cfg(any(
        target_arch = "wasm32",
        all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        )
    ))]
    ReducedMotionChanged(bool),
}

/// The user event type the run loop is built with.
pub(crate) type UserEvent = PlatformEvent;
