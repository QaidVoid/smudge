//! The seam between the run loop and a window system.
//!
//! The driver owns the app and decides when it draws. A backend owns the
//! event loop, the window, the translation of input and everything else that
//! belongs to one window system. The backend tells the driver what happens to
//! the window with events, and the driver asks things of the window with
//! requests. The driver never blocks. It runs on the thread that hands it the
//! events, which is the app's own thread.
//!
//! # A window from another crate
//!
//! The public items of this module are a contract between this crate and
//! Smudge's own backend crates, which show an app where no windowing library
//! fits. Apps have no use for them. They can change in any release, together
//! with the backends that use them.
//!
//! Such a backend implements [`ExternalWindow`] and [`ExternalPresenter`],
//! gathers what the app runs with in a [`Setup`], and opens a
//! [`DriverHandle`] with both. It keeps these rules:
//!
//! - The app starts without a surface. [`ExternalEvent::SurfaceCreated`]
//!   brings one, and [`ExternalEvent::SurfaceLost`] takes it away while the
//!   app goes on. The two take turns.
//! - The driver calls the window only while the backend is inside one of the
//!   methods of the handle. The one exception is
//!   [`ExternalWindow::request_redraw`], which a signal that something else
//!   on the app's thread writes between two calls reaches as well. A window
//!   notes what it is asked for, and the backend acts on it once the call has
//!   returned. It never calls the handle from inside a call of the window or
//!   the presenter.
//! - The backend calls [`DriverHandle::turn`] after the events it handed over,
//!   when the instant that call returned has come, and after every call of
//!   the function that ends its sleep.
//! - A window can stay visible while a dialog of the system has the person's
//!   attention. [`ExternalEvent::Paused`] says so, and the surface stays.
//! - A system with a back action asks [`DriverHandle::takes_back`] after every
//!   call. While that is `false`, the action stays with the system, and while it
//!   is `true`, the backend hands it over with [`ExternalEvent::Back`].
//! - Once [`DriverHandle::closing`] says so, the backend hands over nothing
//!   more and ends the run with [`DriverHandle::finish`].

use std::rc::Rc;
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

#[cfg(all(
    feature = "_window",
    not(target_os = "android"),
    any(feature = "x11", not(target_os = "linux"))
))]
use dpi::PhysicalPosition;
use smudge_core::app::App;
use smudge_core::clipboard::Clipboard;
use smudge_core::geometry::{Point, Rect};
use smudge_core::image::Image;
use smudge_core::input::{ImePurpose, InputEvent};
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::style::Edges;
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::text::TextScale;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use smudge_core::window::SurfaceId;
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::window::{BackProgress, Capability};
use smudge_core::window::{
    Cursor, Haptic, OutputId, TiledEdges, UrlRequest, WindowCommand, WindowState as Geometry,
};
use web_time::Instant;

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::ReaderEvent;
#[cfg(not(target_arch = "wasm32"))]
use crate::driver::logical_size;
#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use crate::embed::target::Frames;
use crate::error::PlatformError;
#[cfg(not(target_arch = "wasm32"))]
use crate::present::ExternalFrames;
use crate::present::Presenter;
use crate::renderer::RendererChoice;

#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
pub(crate) mod embedded;
#[cfg(not(target_arch = "wasm32"))]
mod external;
#[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
pub(crate) mod fake;
#[cfg(all(
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android")),
    any(feature = "x11", not(target_os = "linux"))
))]
pub(crate) mod monitors;
#[cfg(all(
    feature = "_window",
    not(any(target_os = "android", target_os = "linux"))
))]
pub(crate) mod winit;

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
pub use accesskit;

#[cfg(not(target_arch = "wasm32"))]
pub use crate::driver::Setup;
#[cfg(not(target_arch = "wasm32"))]
pub use external::{DriverHandle, ExternalEvent, ExternalPresenter, ExternalWindow, Outcome};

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
    /// Another start of the app was forwarded to it, and what to tell once the app
    /// has it.
    #[cfg(all(
        feature = "_window",
        not(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))
    ))]
    Activation(
        smudge_core::app::Activation,
        Option<std::sync::mpsc::SyncSender<()>>,
    ),
    /// Theme files have been quiet for 50 ms after an edit.
    #[cfg(all(feature = "_window", target_os = "linux"))]
    DesktopThemeChanged,
    /// Selection or drag events are ready on the window's Wayland queue,
    /// so run the loop's about-to-wait even if winit's queue heard nothing.
    #[cfg(all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "linux",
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
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
    HotPatch(crate::hot::Patch),
    /// The patch builder started a patch, or could not build one: show it
    /// in the devtools.
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
    HotBuild(crate::hot::Build),
    /// An event from the accessibility adapter: a request for the initial
    /// tree, an action a user ran in an assistive tool, or a notice that the
    /// platform stopped reading the tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    #[cfg_attr(
        any(not(feature = "_window"), target_os = "android"),
        expect(dead_code, reason = "no adapter runs without a window of this crate")
    )]
    ///
    /// The count of arrived readers tells the window, and the number is the
    /// reader's place in it.
    A11y(Arc<AtomicUsize>, usize, ReaderEvent),
    /// The portal reported its initial appearance or a later change.
    #[cfg(all(
        feature = "_window",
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
    /// The person changed the languages of the browser.
    #[cfg(target_arch = "wasm32")]
    LanguagesChanged,
    /// The page's contrast media query changed.
    #[cfg(target_arch = "wasm32")]
    ContrastChanged(bool),
    /// The system's reduced-motion setting changed, or the watcher learned
    /// the one it holds: hand it to the app.
    #[cfg(any(
        target_arch = "wasm32",
        all(
            feature = "_window",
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
    /// The monitor the window is on.
    pub(crate) output: Option<OutputId>,
    /// Whether the window system ignores the purpose of a text field, so a
    /// password field has to keep the input method off instead.
    pub(crate) ime_off_for_passwords: bool,
    /// Until when the first frame waits for the desktop's first appearance
    /// report, when it does.
    #[cfg(all(
        feature = "_window",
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

impl SurfaceInfo {
    /// Describes a surface of `size` physical pixels, with `scale` physical
    /// pixels per logical pixel, that fills its screen.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn new(size: (u32, u32), scale: f32) -> SurfaceInfo {
        SurfaceInfo {
            size,
            scale,
            geometry: Geometry::default().with_size(logical_size(size, scale)),
            output: None,
            ime_off_for_passwords: false,
            #[cfg(all(
                feature = "_window",
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            first_frame_hold: None,
        }
    }
}

/// What a backend tells the driver.
#[cfg_attr(
    any(
        not(feature = "_window"),
        target_os = "android",
        target_arch = "wasm32",
        all(target_os = "linux", not(feature = "x11"))
    ),
    expect(dead_code, reason = "each window system sends only a part of them")
)]
pub(crate) enum BackendEvent {
    /// The window system opened a surface, the first one or the one after a
    /// [`BackendEvent::SurfaceLost`].
    SurfaceCreated(SurfaceInfo),
    /// The surface is about to go away. The driver has let go of it when the
    /// call returns, and keeps the app.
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
    /// before the call returns. The frame counts as the one at this time, or
    /// at the moment where the window system tells none.
    Redraw(Option<Instant>),
    /// Whether something else has the person's attention, while the surface
    /// stays. It keeps its value until the next one, also without a surface.
    Paused(bool),
    /// How long a finger rests before it is a long press, which the person can
    /// choose on some systems.
    LongPressTime(Duration),
    /// Whether other windows cover this one whole, so nothing it presents
    /// shows.
    #[cfg(feature = "gpu")]
    #[cfg_attr(
        all(feature = "_window", target_os = "linux"),
        expect(dead_code, reason = "no window system of Linux tells it")
    )]
    Covered(bool),
    /// What the system covers of the window changed, in logical pixels.
    #[cfg(not(target_arch = "wasm32"))]
    Insets {
        /// What the bars and the cutout cover at each edge.
        safe_area: Edges<f32>,
        /// How far the on-screen keyboard reaches above the safe area.
        keyboard: f32,
    },
    /// The person wants text at another size.
    #[cfg(not(target_arch = "wasm32"))]
    TextScale(TextScale),
    /// The gesture of the back action moved, or ended without the action.
    #[cfg(not(target_arch = "wasm32"))]
    BackProgress(Option<BackProgress>),
    /// The person asked to go back.
    #[cfg(not(target_arch = "wasm32"))]
    Back,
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
    ConnectionLost(PlatformError),
}

/// What the driver asks of a window, while it has a surface.
#[derive(Debug)]
#[non_exhaustive]
pub enum SurfaceRequest<'a> {
    /// Show the window, if it waited for its first frame.
    #[cfg(all(
        feature = "_window",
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
    /// Keep the screen on while the window is in sight, or no longer. A new
    /// surface starts without it.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "a web page has no use for it yet")
    )]
    InhibitIdle(bool),
    /// Open this link in another app, and answer it once that is known. A
    /// window that opens none drops it, which counts as an answer too.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "a web page opens no links yet")
    )]
    OpenUrl(UrlRequest),
    /// Let the finger on the screen feel this.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "a web page has no such effects yet")
    )]
    Haptic(Haptic),
}

/// The window system an app runs on.
///
/// Every backend of this crate that a build compiles is a variant, so the
/// driver calls it without a trait object. A window from another crate is the
/// one behind a trait.
pub(crate) enum Backend {
    /// A window of the windowing library, on desktop and web targets.
    #[cfg(all(
        feature = "_window",
        not(any(target_os = "android", target_os = "linux"))
    ))]
    Winit(Box<winit::WinitWindow>),
    /// A window that another crate provides.
    #[cfg(not(target_arch = "wasm32"))]
    External(Rc<dyn ExternalWindow>),
    /// A surface that a host program draws.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    Embedded(embedded::EmbeddedWindow),
    /// A surface of a desktop shell or an ordinary window on Wayland.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    Layer(crate::wayland::LayerWindow),
    /// A window on X11.
    #[cfg(all(feature = "x11", target_os = "linux"))]
    X11(crate::x11::X11Window),
    /// A window in memory.
    #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
    Fake(fake::FakeWindow),
}

/// Starts posting the desktop's appearance through `waker`, now and whenever it
/// changes, until the watch ends.
#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
fn follow_desktop(waker: &Waker) -> crate::color_scheme::Watch {
    let waker = waker.clone();
    crate::color_scheme::start(move |report| {
        waker.post(PlatformEvent::AppearanceChanged(report));
    })
}

/// Starts posting the desktop's reduced-motion setting through `waker`, now and
/// whenever it changes, until the watch ends.
#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
fn follow_motion(waker: &Waker) -> crate::color_scheme::Watch {
    let waker = waker.clone();
    crate::color_scheme::start_reduced_motion(move |reduced| {
        waker.post(PlatformEvent::ReducedMotionChanged(reduced));
    })
}

/// Returns whether nothing used the token yet that somebody started the program
/// with, and counts it as used.
///
/// It lets one window come to the front, so neither a later window nor a later
/// run in the same process gets it.
#[cfg(all(
    feature = "_window",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
pub(crate) fn is_first_start() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static TAKEN: AtomicBool = AtomicBool::new(false);
    !TAKEN.swap(true, Ordering::Relaxed)
}

/// Converts a physical desktop position to logical pixels. Canvas positions
/// are relative to the browser viewport and do not enter desktop geometry.
#[cfg(all(
    feature = "_window",
    not(target_os = "android"),
    any(feature = "x11", not(target_os = "linux"))
))]
pub(crate) fn desktop_position(physical: PhysicalPosition<i32>, scale: f32) -> Option<Point> {
    if cfg!(target_arch = "wasm32") || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let logical = physical.to_logical::<f32>(f64::from(scale));
    Some(Point {
        x: logical.x,
        y: logical.y,
    })
}

#[cfg_attr(
    not(all(feature = "_window", not(target_os = "android"))),
    expect(
        unused_variables,
        reason = "a window from another crate has no use for them"
    )
)]
impl Backend {
    /// Carries out `request`, and returns whether the window system took it.
    pub(crate) fn request(&mut self, request: SurfaceRequest<'_>) -> bool {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref mut window) => window.request(request),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(ref window) => window.request(request),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref mut window) => window.request(&request),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref mut window) => window.request(request),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref mut window) => window.request(request),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(ref mut window) => window.request(request),
        }
    }

    /// Lets a window from another crate tell `app` what it knows before the
    /// view is built.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prepare(&self, app: &mut App) {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(_) => {}
            Backend::External(ref window) => window.prepare(app),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => {}
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => {}
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => {}
            #[cfg(all(test, feature = "_window"))]
            Backend::Fake(_) => {}
        }
    }

    /// Tells a window from another crate that the app has handled its input.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn input_done(&self) {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(_) => {}
            Backend::External(ref window) => window.input_done(),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => {}
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => {}
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => {}
            #[cfg(all(test, feature = "_window"))]
            Backend::Fake(_) => {}
        }
    }

    /// Lends the window's native handles to the code of `surface` for as long
    /// as the window is there.
    #[cfg(all(feature = "_window", not(target_os = "android")))]
    pub(crate) fn lend_handles(&self, surface: SurfaceId) {
        match *self {
            #[cfg(not(target_os = "linux"))]
            Backend::Winit(ref window) => {
                if let Some(window) = &window.window {
                    let window = Arc::downgrade(window);
                    crate::handle::opened(surface, window);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => {}
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => {}
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.lend_handles(surface),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.lend_handles(surface),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.lend_handles(surface),
        }
    }

    /// Returns what the window system can do.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn capabilities(&self) -> Vec<Capability> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => window.capabilities(),
            Backend::External(ref window) if window.has_input_method() => {
                vec![Capability::Toplevel, Capability::InputMethod]
            }
            Backend::External(_) => vec![Capability::Toplevel],
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.host.capabilities.clone(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.capabilities(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.capabilities(),
            #[cfg(all(test, feature = "_window"))]
            Backend::Fake(ref window) => window.capabilities().to_vec(),
        }
    }

    /// Returns whether the window is maximized.
    pub(crate) fn maximized(&self) -> bool {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => window.is_maximized(),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => false,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.state().maximized,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.maximized(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.maximized(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => false,
        }
    }

    /// Returns whether the window covers a whole screen.
    pub(crate) fn fullscreen(&self) -> bool {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => window.covers_screen(),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => false,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.state().fullscreen,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.fullscreen(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.fullscreen(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => false,
        }
    }

    /// Returns the edges of the window that touch another one or the edge of the
    /// screen, as far as the window system tells.
    pub(crate) fn tiled(&self) -> TiledEdges {
        match *self {
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.state().tiled,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.tiled(),
            _ => TiledEdges::default(),
        }
    }

    /// Returns whether the window system shows the window as the active one, as far as
    /// it tells apart from the focus.
    pub(crate) fn active(&self) -> bool {
        match *self {
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.state().active,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.active(),
            _ => false,
        }
    }

    /// Returns whether the app stops while there is no surface. A window from
    /// another crate can lose its surface because nobody looks at the app,
    /// whose timers then wait while it hears from other threads.
    pub(crate) fn stops_without_surface(&self) -> bool {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(_) => false,
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => true,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => false,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => false,
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => false,
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.stops_without_surface(),
        }
    }

    /// Returns whether the backend itself hides the pointer that the app locks, once
    /// the system keeps it in place, and shows it when the system lets go.
    pub(crate) fn hides_locked_pointer(&self) -> bool {
        match *self {
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => true,
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => true,
            _ => false,
        }
    }

    /// Returns whether the window has the input focus now. A window from
    /// another crate has it from the start, and reports later changes as input.
    pub(crate) fn focused(&self) -> bool {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => window.has_focus(),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => true,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.focused(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.focused(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.focused(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.focused(),
        }
    }

    /// Returns how far apart to start the frames of an app that keeps itself
    /// awake, or `None` when the window system paces redraws itself.
    pub(crate) fn frame_period(&self) -> Option<Duration> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => winit::frame_period(window.window.as_ref()?),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => None,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => None,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => None,
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => None,
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => Some(crate::driver::DEFAULT_PERIOD),
        }
    }

    /// Returns how often the display refreshes in a second, where the window
    /// knows that and the app's list of monitors does not.
    pub(crate) fn refresh_rate(&self) -> Option<f32> {
        match *self {
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(ref window) => window.refresh_rate(),
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(_) => None,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => None,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => None,
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => None,
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => None,
        }
    }

    /// Asks for a [`BackendEvent::Redraw`]. Calls before it arrives ask for
    /// one only, and calls while there is no surface do nothing.
    pub(crate) fn request_redraw(&self) {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => window.request_redraw(),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(ref window) => window.request_redraw(),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.wanted.set(true),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.request_redraw(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.request_redraw(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.request_redraw(),
        }
    }

    /// Returns what does the same as [`Backend::request_redraw`] for the
    /// callbacks of the app, which can outlive the window.
    pub(crate) fn redraw_handle(&self) -> Rc<dyn Fn()> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => window.redraw_handle(),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(ref window) => {
                let window = Rc::clone(window);
                Rc::new(move || window.request_redraw())
            }
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(ref window) => window.redraw_handle(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.redraw_handle(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.redraw_handle(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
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
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => winit::create_presenter(
                window.shown(),
                window.see_through,
                choice,
                size.0,
                size.1,
                show_damage,
            ),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(ref window) => Ok(Presenter::External(ExternalFrames::new(
                window.presenter(size)?,
                size,
            ))),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => Ok(Presenter::Embedded(Box::new(Frames::new(size)))),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.presenter(choice, size, show_damage),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.presenter(choice, size, show_damage),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(ref window) => window.presenter(size, show_damage),
        }
    }

    /// Opens the clipboard the app uses.
    pub(crate) fn clipboard(&self) -> Box<dyn Clipboard> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => window.clipboard(),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(ref window) => window.clipboard(),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => Box::new(smudge_core::clipboard::MemoryClipboard::default()),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.clipboard(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.clipboard(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => Box::new(smudge_core::clipboard::MemoryClipboard::default()),
        }
    }

    /// Returns whether the window keeps where it belongs while it has no
    /// surface.
    pub(crate) fn keeps_its_place(&self) -> bool {
        match self {
            #[cfg(all(
                feature = "_window",
                not(any(target_arch = "wasm32", target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(_) => true,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => true,
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => true,
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(window) => window.capabilities().contains(&Capability::Hide),
            _ => false,
        }
    }

    /// Returns whether the window system is known to hold the next frame back.
    pub(crate) fn is_blocked(&self) -> bool {
        match self {
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(window) => window.is_blocked(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(window) => window.is_blocked(),
            _ => false,
        }
    }

    /// Hands the system's colors and contrast to `app`, and starts posting
    /// their changes through `waker`.
    pub(crate) fn watch_appearance(&mut self, _app: &mut App, waker: &Waker) {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref mut window) => window.watch_appearance(_app, waker),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => {}
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => {}
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.keep(follow_desktop(waker)),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.keep(follow_desktop(waker)),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => {}
        }
    }

    /// Hands the system's reduced-motion setting to `app`, and starts
    /// posting its changes through `waker`.
    pub(crate) fn watch_reduced_motion(&mut self, _app: &mut App, waker: &Waker) {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(_) => winit::watch_reduced_motion(_app, waker),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => {}
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => {}
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.keep(follow_motion(waker)),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.keep(follow_motion(waker)),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => {}
        }
    }

    /// Returns the count of accessibility readers that arrived in this run,
    /// which advances as each one asks for its first tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn reader_generation(&self) -> Arc<AtomicUsize> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref window) => Arc::clone(&window.reader_generation),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => Arc::default(),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => Arc::default(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(_) => Arc::default(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(_) => Arc::default(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => Arc::default(),
        }
    }

    /// Hands `update` to the accessibility reader, if there is one.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn update_a11y(&mut self, update: impl FnOnce() -> accesskit::TreeUpdate) {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Backend::Winit(ref mut window) => window.update_a11y(update),
            #[cfg(not(target_arch = "wasm32"))]
            Backend::External(_) => drop(update),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(_) => drop(update),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(ref window) => window.tell_readers(update),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(ref window) => window.tell_readers(update),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Backend::Fake(_) => drop(update),
        }
    }

    /// Returns whether the owner of the surface asks for the accessibility
    /// updates itself, after each of its calls.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn asks_for_a11y(&self) -> bool {
        self.is_embedded() || matches!(self, Backend::External(_))
    }

    /// Returns whether a host program draws the surface.
    pub(crate) fn is_embedded(&self) -> bool {
        #[cfg(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        return matches!(self, Backend::Embedded(_));
        #[cfg(not(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        )))]
        false
    }

    /// Returns whether this is the window the windowing library names `id`.
    #[cfg(all(
        feature = "_window",
        not(any(target_os = "android", target_os = "linux"))
    ))]
    pub(crate) fn is_winit(&self, id: ::winit::window::WindowId) -> bool {
        match *self {
            Backend::Winit(ref window) => window.is(id),
            #[cfg(not(target_arch = "wasm32"))]
            _ => false,
        }
    }

    /// Returns what names the window's surface on the Wayland connection.
    #[cfg(all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "linux",
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    pub(crate) fn wayland_surface(&self) -> Option<usize> {
        match *self {
            Backend::Winit(ref window) => window.wayland_surface(),
            _ => None,
        }
    }

    /// Returns the window of the windowing library, for its event handler.
    #[cfg(all(
        feature = "_window",
        not(any(target_os = "android", target_os = "linux"))
    ))]
    pub(crate) fn winit(&mut self) -> &mut winit::WinitWindow {
        match *self {
            Backend::Winit(ref mut window) => window,
            #[cfg(not(target_arch = "wasm32"))]
            _ => unreachable!("only the winit event handler asks for its window"),
        }
    }
}
