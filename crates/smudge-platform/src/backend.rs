//! The seam between the run loop and a window system.
//!
//! The [`Driver`](crate::driver::Driver) owns the app and decides when it
//! draws. A backend owns the event loop, the window, the translation of input
//! and everything else that belongs to one window system. The backend hands
//! the driver a [`BackendEvent`] for everything that happens to the window,
//! and the driver answers through [`Backend`]. The services of this crate
//! that work on other threads reach the driver through a [`Waker`].
//!
//! The driver runs wherever the backend's event loop runs, and never blocks.
//! It hands a [`Presenter`] whole frames, as a display list with its damage,
//! so a presenter is free to draw them without a pixel buffer.

use std::rc::Rc;
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use smudge_core::app::App;
use smudge_core::clipboard::Clipboard;
use smudge_core::geometry::{Point, Rect};
use smudge_core::image::Image;
use smudge_core::input::{ImePurpose, InputEvent};
use smudge_core::window::{Cursor, WindowCommand, WindowState as Geometry};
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
use web_time::Instant;

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::ReaderEvent;
use crate::error::PlatformError;
use crate::present::Presenter;
use crate::renderer::RendererChoice;

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod fake;
#[cfg(not(target_os = "android"))]
pub(crate) mod winit;

/// What the services of this crate post to the run loop through a [`Waker`].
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
    A11y(usize, ReaderEvent),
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

/// Posts to the run loop from any thread.
///
/// An event posted while the loop is busy keeps it from sleeping, so no wake
/// is lost.
#[derive(Clone)]
pub(crate) struct Waker(Arc<dyn Fn(PlatformEvent) + Send + Sync>);

impl Waker {
    /// Creates a waker that hands every event to `post`, which gives it to
    /// the event loop and ends its sleep.
    pub(crate) fn new(post: impl Fn(PlatformEvent) + Send + Sync + 'static) -> Waker {
        Waker(Arc::new(post))
    }

    /// Ends the loop's sleep, so the app takes the messages waiting for it.
    pub(crate) fn wake(&self) {
        self.post(PlatformEvent::Wake);
    }

    /// Hands `event` to the driver on the thread that runs the loop. A loop
    /// that has ended drops it.
    pub(crate) fn post(&self, event: PlatformEvent) {
        (self.0)(event);
    }
}

/// A surface as it stands when the window system opens it.
pub(crate) struct SurfaceInfo {
    /// The extent in physical pixels, which can be empty.
    pub(crate) size: (u32, u32),
    /// The number of physical pixels per logical pixel.
    pub(crate) scale: f32,
    /// The window's geometry on the desktop.
    pub(crate) geometry: Geometry,
    /// Whether the window system ignores the purpose of a text field, so a
    /// password field has to keep the input method off instead.
    pub(crate) ime_off_for_passwords: bool,
    /// Until when the first frame waits for the desktop's first appearance
    /// report, when it does.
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
    pub(crate) first_frame_hold: Option<Instant>,
}

/// What a backend tells the driver.
pub(crate) enum BackendEvent {
    /// The window system opened a surface, the first one or the one after a
    /// [`BackendEvent::SurfaceLost`].
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "winit opens one window, with the driver")
    )]
    SurfaceCreated(SurfaceInfo),
    /// The surface is about to go away. The driver has let go of it when the
    /// call returns, and keeps the app.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "a winit window keeps its surface while it is open"
        )
    )]
    SurfaceLost,
    /// The window has a new extent or scale.
    Configured {
        /// The extent in physical pixels, which can be empty.
        size: (u32, u32),
        /// The number of physical pixels per logical pixel.
        scale: f32,
        /// Whether the window is maximized.
        maximized: bool,
    },
    /// The window has a new scale, and with it a new extent and position on
    /// the desktop, which the app learns as one change.
    Rescaled {
        /// The extent in physical pixels, which can be empty.
        size: (u32, u32),
        /// The number of physical pixels per logical pixel.
        scale: f32,
        /// Whether the window is maximized.
        maximized: bool,
        /// The position, if the window system reports one.
        position: Option<Point>,
    },
    /// The window moved, to a position in logical desktop pixels if the
    /// window system reports one.
    Moved(Option<Point>),
    /// The surface takes a frame now. The driver draws and presents it
    /// before the call returns.
    Redraw,
    /// Whether other windows cover this one whole, so nothing it presents
    /// shows.
    #[cfg(feature = "gpu")]
    Covered(bool),
    /// The input of one event of the window system, in order. It can be
    /// empty, for an event that concerns input but carries none.
    Input(Vec<InputEvent>),
    /// The window system switched to this color scheme.
    #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
    ColorScheme(smudge_core::theme::ColorScheme),
    /// The user or the window system closed the window.
    Closed,
    /// The connection to the window system broke, so the run ends with this
    /// error and nothing is asked of the window anymore.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "a page has no connection")
    )]
    ConnectionLost(PlatformError),
}

/// What the driver asks of a window.
#[derive(Debug)]
pub(crate) enum SurfaceRequest<'a> {
    /// Show the window, if it waited for its first frame.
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
    Show,
    /// Show this title.
    Title(&'a str),
    /// Show this icon, or none.
    Icon(Option<&'a Image>),
    /// Carry out a command of the app. Closing is the driver's own part.
    Command(WindowCommand),
    /// Show this cursor over the window.
    Cursor(Cursor),
    /// Show or hide the cursor.
    CursorVisible(bool),
    /// Lock the pointer to the window, or free it.
    PointerLock(bool),
    /// Tell the input method what the focused text is for.
    ImePurpose(ImePurpose),
    /// Turn the input method on or off.
    ImeAllowed(bool),
    /// Tell the input method where the text is, in logical pixels.
    ImeArea(Rect),
}

/// The window system an app runs on.
///
/// Every backend a build compiles is a variant, so the driver calls it
/// without a trait object. An Android build compiles none yet, so there is no
/// value of this type and no run there.
pub(crate) enum Backend {
    /// A window of the windowing library, on desktop and web targets.
    #[cfg(not(target_os = "android"))]
    Winit(winit::WinitWindow),
    /// A window in memory.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    Fake(fake::FakeWindow),
}

impl Backend {
    /// Carries out `request`, and returns whether the window system took it.
    pub(crate) fn request(&mut self, request: SurfaceRequest<'_>) -> bool {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref mut window) => window.request(request),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(ref mut window) => window.request(&request),
        }
    }

    /// Returns whether the window is maximized.
    pub(crate) fn maximized(&self) -> bool {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref window) => window.window.is_maximized(),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => false,
        }
    }

    /// Returns whether the window has the input focus now.
    pub(crate) fn focused(&self) -> bool {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref window) => window.window.has_focus(),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.focused(),
        }
    }

    /// Returns how far apart to start the frames of an app that keeps itself
    /// awake, or `None` when the window system paces redraws itself.
    pub(crate) fn frame_period(&self) -> Option<Duration> {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref window) => winit::frame_period(&window.window),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => Some(crate::driver::DEFAULT_PERIOD),
        }
    }

    /// Asks for a [`BackendEvent::Redraw`]. Calls before it arrives ask for
    /// one only, and calls while there is no surface do nothing.
    pub(crate) fn request_redraw(&self) {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref window) => window.window.request_redraw(),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.request_redraw(),
        }
    }

    /// Returns what does the same as [`Backend::request_redraw`] for the
    /// callbacks of the app, which can outlive the window.
    pub(crate) fn redraw_handle(&self) -> Rc<dyn Fn()> {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref window) => window.redraw_handle(),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.redraw_handle(),
        }
    }

    /// Creates what presents frames of `size` physical pixels to the surface.
    pub(crate) fn presenter(
        &self,
        choice: RendererChoice,
        size: (u32, u32),
        show_damage: bool,
    ) -> Result<Presenter, PlatformError> {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref window) => {
                winit::create_presenter(&window.window, choice, size.0, size.1, show_damage)
            }
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.presenter(size, show_damage),
        }
    }

    /// Opens the clipboard the app uses. A clipboard that needs the event
    /// loop wakes it through `waker`.
    pub(crate) fn clipboard(&mut self, waker: &Waker) -> Box<dyn Clipboard> {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref mut window) => window.clipboard(waker),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => Box::new(smudge_core::clipboard::MemoryClipboard::default()),
        }
    }

    /// Hands the system's colors and contrast to `app`, and starts posting
    /// their changes through `waker`.
    pub(crate) fn watch_appearance(&mut self, app: &mut App, waker: &Waker) {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref mut window) => window.watch_appearance(app, waker),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => {}
        }
    }

    /// Hands the system's reduced-motion setting to `app`, and starts
    /// posting its changes through `waker`.
    pub(crate) fn watch_reduced_motion(&mut self, app: &mut App, waker: &Waker) {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(_) => winit::watch_reduced_motion(app, waker),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => {}
        }
    }

    /// Returns the count of accessibility readers that arrived in this run,
    /// which advances as each one asks for its first tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn reader_generation(&self) -> Arc<AtomicUsize> {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref window) => Arc::clone(&window.reader_generation),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => Arc::default(),
        }
    }

    /// Hands `update` to the accessibility reader, if there is one.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn update_a11y(&mut self, update: impl FnOnce() -> accesskit::TreeUpdate) {
        match *self {
            #[cfg(not(target_os = "android"))]
            Backend::Winit(ref mut window) => window.adapter.update_if_active(update),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => drop(update),
        }
    }

    /// Returns the window of the windowing library, for its event handler.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn winit(&mut self) -> &mut winit::WinitWindow {
        match *self {
            Backend::Winit(ref mut window) => window,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            Backend::Fake(_) => unreachable!("only the winit event handler asks for its window"),
        }
    }
}
