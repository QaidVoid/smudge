//! The window, its run loop and the frames it presents.

use std::num::NonZeroU32;
use std::ops::ControlFlow as ScriptFlow;
use std::rc::Rc;
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::{AtomicUsize, Ordering};

use smudge_core::app::{App, AppConfig, FrameOutput, FrameStats, RepaintMode};
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::clipboard::MemoryClipboard;
use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::InputEvent;
use smudge_core::theme::{ColorToken, ColorValue};
use smudge_core::window::{Cursor, WindowCommand, WindowState as Geometry};
use softbuffer::{Context, Surface};
use std::time::Duration;

use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, WindowHandle,
};
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
use winit::window::WindowAttributes;
use winit::window::{CursorGrabMode, CursorIcon, ResizeDirection, Window, WindowId};

#[cfg(not(target_family = "wasm"))]
use crate::desktop_theme::{Locations, watch::DesktopTheme};
use crate::error::PlatformError;
use crate::events::EventTranslator;
use crate::present::{Attempt, CpuFrames, PresentStats, PresentStatsHandle, RasterDraw};
use crate::renderer::RendererChoice;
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
use crate::wayland_data_device::WaylandDataDevice;
#[cfg(feature = "gpu")]
use smudge_gpu::AdapterSummary;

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

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
#[derive(Clone)]
struct A11yHandler {
    window_id: WindowId,
    generation: Arc<AtomicUsize>,
    proxy: winit::event_loop::EventLoopProxy<UserEvent>,
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl A11yHandler {
    fn send(&self, generation: usize, window_event: accesskit_winit::WindowEvent) {
        let event = accesskit_winit::Event {
            window_id: self.window_id,
            window_event,
        };
        let _ = self
            .proxy
            .send_event(PlatformEvent::A11y(generation, event));
    }
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl accesskit::ActivationHandler for A11yHandler {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        let next = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.send(next, accesskit_winit::WindowEvent::InitialTreeRequested);
        None
    }
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl accesskit::ActionHandler for A11yHandler {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        self.send(
            self.generation.load(Ordering::Acquire),
            accesskit_winit::WindowEvent::ActionRequested(request),
        );
    }
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl accesskit::DeactivationHandler for A11yHandler {
    fn deactivate_accessibility(&mut self) {
        self.send(
            self.generation.load(Ordering::Acquire),
            accesskit_winit::WindowEvent::AccessibilityDeactivated,
        );
    }
}

/// The user event type the run loop is built with.
type UserEvent = PlatformEvent;

#[cfg(target_arch = "wasm32")]
#[path = "window_web.rs"]
mod web;
#[cfg(any(test, target_arch = "wasm32"))]
#[path = "web_appearance.rs"]
mod web_appearance;

/// The measurement hook that receives one pair of statistics per presented
/// frame.
///
/// The platform calls it after each present with the frame's pipeline
/// statistics and what the present did. Nothing in the library sets it: it
/// exists so a benchmark can record one entry per frame while the frames run.
pub type FrameHook = Rc<dyn Fn(FrameStats, PresentStats)>;

/// The measurement hook that injects scripted input before a frame runs.
///
/// The platform calls it with the app before every frame but the first, which
/// mounts the app and lays it out, and the hook delivers input through [`App::handle_event`], which is the path every real
/// event takes. Nothing in the library sets it: it exists so a benchmark can
/// script input on the window backend, where nothing else can reach the app
/// between frames. The time from a call to the end of that frame's present is
/// the event's latency. Like [`FrameHook`], the hook is shared, so it keeps
/// any counter it needs behind a `Cell` or an `Rc`.
pub type EventHook = Rc<dyn Fn(&mut App)>;

/// The settings a window opens with.
#[derive(Clone)]
pub struct WindowOptions {
    /// The text shown in the window's title bar.
    pub title: String,
    /// The initial unmaximized content size in logical pixels.
    pub size: Size,
    /// The initial top-left corner in logical desktop pixels.
    ///
    /// This is a best-effort request. An off-screen or ambiguous position is
    /// ignored, as is any position on Wayland or the web.
    pub position: Option<Point>,
    /// Whether to request a maximized window at startup.
    ///
    /// The window system can decline the request. The web ignores it.
    pub maximized: bool,
    /// The color the renderer fills the surface with before replaying the display list.
    ///
    /// A translucent literal is rejected before a window opens. Tokens resolve
    /// in the app's root scope; a translucent token is reported and drawn
    /// opaque. The default is `--window`, which follows the color scheme.
    pub clear_color: ColorValue,
    /// How much of the surface each frame repaints.
    pub repaint: RepaintMode,
    /// Whether every present tints the pixels the frame repainted.
    ///
    /// A debugging aid for damage regressions: while it is on, the CPU
    /// renderer keeps a pixmap of the frame, and every present copies the
    /// whole pixmap and blends a translucent tint over the frame's damage
    /// rectangles in the window buffer alone, so the window shows what each
    /// frame paid for. Damage presentation is off while the overlay is on, and
    /// neither the renderer's pixmap nor a later frame keeps a tint.
    ///
    /// The overlay exists on the CPU renderer only, so it makes
    /// [`RendererChoice::Auto`] pick the CPU renderer, and it cannot be
    /// combined with [`RendererChoice::Gpu`]. With the `devtools` feature of
    /// the `smudge` crate, the devtools panel's damage tint is its run-time
    /// form, which works on either renderer.
    pub show_damage: bool,
    /// Which renderer presents the frames.
    ///
    /// [`RendererChoice::Cpu`] is the default, with or without the `gpu`
    /// feature. [`RendererChoice::Auto`] uses the GPU renderer only when the
    /// window's adapter is a real GPU, and falls back to the CPU renderer on
    /// a software rasterizer, without one, or on a window the GPU cannot
    /// present to. [`RendererChoice::Gpu`] never falls back to the CPU
    /// renderer: it fails the run when the `gpu` feature is off or no Vulkan,
    /// Metal or DX12 adapter can present to the window.
    ///
    /// The [`crate::renderer::RENDERER_ENVIRONMENT`] variable, set to `cpu`,
    /// `gpu` or `auto`, overrides the value here when the window opens, so a
    /// machine can switch renderer without a rebuild.
    pub renderer: RendererChoice,
    /// Where the platform publishes presentation statistics, when given.
    ///
    /// Pass a [`PresentStatsHandle`] and keep the original to read the
    /// [`PresentStats`] of the most recent present while the window runs.
    /// Without one the platform skips publishing.
    pub stats: Option<PresentStatsHandle>,
    /// Measurement hook: runs after every presented frame.
    ///
    /// The hook receives the frame's [`FrameStats`] and the present's
    /// [`PresentStats`], in that order. It runs on the main thread between
    /// frames and must not touch the window. A frame rendered while the
    /// surface has no pixel, for example while the window is minimized, is not
    /// presented, so it neither calls the hook nor counts toward the frame
    /// limit.
    pub on_frame: Option<FrameHook>,
    /// Measurement hook: injects input before every frame.
    ///
    /// The hook receives the app and may hand it input events through
    /// [`App::handle_event`], which is the path every real event takes, so the
    /// frame that follows shows the event and measures its latency. A run with
    /// this hook draws frames back to back like a run with a tick. Like a
    /// ticked frame, a frame whose input changed nothing presents nothing, so
    /// it neither calls [`WindowOptions::on_frame`] nor counts toward the
    /// frame limit. A hook that must reach its limit changes something in
    /// every frame.
    pub on_event: Option<EventHook>,
    /// Measurement hook: closes the window after this many presented frames.
    ///
    /// A run that must last a fixed number of frames sets this instead of
    /// waiting for the user to close the window. Until the limit is reached,
    /// every presented frame asks for the next one, as if the app ran a tick,
    /// so a window whose app has nothing more to draw still closes: such a
    /// frame presents the last picture again, paced by the display. A frame
    /// that presents nothing, because the surface has no pixels to show, asks
    /// for none, so the run waits for the window to change instead of
    /// spinning. A frame the GPU renderer's surface had no texture for is
    /// attempted again after a short wait, and counts once it is presented.
    pub frame_limit: Option<u64>,
    /// Whether the window system draws its own decorations around the
    /// window.
    ///
    /// An application that draws its own title bar turns this off and starts
    /// moves and resizes itself through the window commands.
    pub decorations: bool,
    /// The smallest size the user can resize the window to, in logical
    /// pixels.
    ///
    /// `None`, the default, puts no limit on the resize.
    pub min_size: Option<Size>,
    /// The name the window system reports for the application.
    ///
    /// On Wayland this is the `xdg_toplevel` app id, and on X11 both parts of
    /// the WM_CLASS, so a desktop can match the window to a `.desktop` entry.
    /// On the other platforms the field has no effect.
    pub app_id: Option<String>,
    /// The window's icon, which
    /// [`window::set_icon`](smudge_core::window::set_icon) changes while it
    /// runs.
    ///
    /// On Wayland the desktop takes the icon from the desktop file that
    /// [`app_id`](Self::app_id) names, and on macOS and the web the window
    /// has no icon, so the field has no effect there.
    pub icon: Option<smudge_core::image::Image>,
    /// The id of a `<canvas>` element on the page that the window draws
    /// into, on the web.
    ///
    /// `None`, the default, appends a new canvas to the page's body. With an
    /// id, the window takes the page's own canvas, keeps the size and style
    /// the page gives it instead of applying [`size`](Self::size), and
    /// follows that size as it changes. An id that names no element, or an
    /// element that is not a canvas, makes the run return
    /// [`PlatformError::WebCanvas`] before the event loop starts. Off the web
    /// the field is ignored.
    pub web_canvas: Option<String>,
}

impl WindowOptions {
    /// Sets the window title and its requested size in logical pixels.
    /// All other options keep their defaults.
    ///
    /// ```
    /// use smudge_core::geometry::Size;
    /// use smudge_platform::WindowOptions;
    ///
    /// let options = WindowOptions::new("Counter", Size::new(280.0, 140.0));
    /// assert_eq!(options.title, "Counter");
    /// assert_eq!(options.size, Size::new(280.0, 140.0));
    /// assert_eq!(options.decorations, WindowOptions::default().decorations);
    /// ```
    pub fn new(title: impl Into<String>, size: Size) -> Self {
        Self {
            title: title.into(),
            size,
            ..Self::default()
        }
    }
}

impl Default for WindowOptions {
    fn default() -> Self {
        WindowOptions {
            title: String::new(),
            size: Size {
                width: 1024.0,
                height: 768.0,
            },
            position: None,
            maximized: false,
            clear_color: ColorToken::WINDOW.into(),
            repaint: RepaintMode::Damage,
            show_damage: false,
            renderer: RendererChoice::default(),
            stats: None,
            on_frame: None,
            on_event: None,
            frame_limit: None,
            decorations: true,
            min_size: None,
            app_id: None,
            icon: None,
            web_canvas: None,
        }
    }
}

impl std::fmt::Debug for WindowOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowOptions")
            .field("title", &self.title)
            .field("size", &self.size)
            .field("position", &self.position)
            .field("maximized", &self.maximized)
            .field("clear_color", &self.clear_color)
            .field("repaint", &self.repaint)
            .field("show_damage", &self.show_damage)
            .field("renderer", &self.renderer)
            .field("stats", &self.stats)
            .field("on_frame", &self.on_frame.is_some())
            .field("on_event", &self.on_event.is_some())
            .field("frame_limit", &self.frame_limit)
            .field("decorations", &self.decorations)
            .field("min_size", &self.min_size)
            .field("app_id", &self.app_id)
            .field("icon", &self.icon.is_some())
            .field("web_canvas", &self.web_canvas)
            .finish()
    }
}

/// Opens a window and runs frames until the window closes.
///
/// `build` runs once, when the window first appears, and mounts the element it
/// returns. A frame runs after a reactive signal wakes an effect, after a
/// message from another thread arrives, after a resize or a scale change, and
/// once per frame while a tick is installed. Otherwise the window waits for
/// the next event.
///
/// Call this from the main thread. The event loop takes over the calling
/// thread until the window closes.
///
/// Platform-specific:
///
/// - **Web:** the loop runs on the browser's own event loop, so this returns
///   `Ok(())` as soon as the loop is started, before the window opens. See
///   [`run_with`] for the details.
///
/// # Errors
///
/// Returns [`PlatformError::ClearColor`] when [`WindowOptions::clear_color`]
/// is a translucent literal, [`PlatformError::Renderer`] when the
/// [`WindowOptions::renderer`] choice or its environment override cannot be
/// used, [`PlatformError::EventLoop`] when the event loop cannot be
/// created or run, [`PlatformError::Window`] when the window cannot be
/// created, and [`PlatformError::Surface`] when the presentation surface
/// cannot be created, resized or presented.
///
/// # Examples
///
/// ```no_run
/// use smudge_core::geometry::{Color, Size};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_platform::{WindowOptions, run};
///
/// run(
///     WindowOptions {
///         title: String::from("Smudge"),
///         size: Size {
///             width: 320.0,
///             height: 200.0,
///         },
///         clear_color: Color::WHITE.into(),
///         ..WindowOptions::default()
///     },
///     || panel().width(px(120.0)).height(px(40.0)).background(Color::BLACK),
/// )?;
/// # Ok::<(), smudge_platform::PlatformError>(())
/// ```
pub fn run<E: IntoElement + 'static>(
    options: WindowOptions,
    build: impl FnOnce() -> E + 'static,
) -> Result<(), PlatformError> {
    run_with(options, build, |_| {})
}

/// Opens a window, hands the app to `configure`, and runs frames until the
/// window closes.
///
/// Behaves like [`run`], and calls `configure` once after `build` has mounted
/// its element and before the first frame. Use it to install a per-frame
/// driver with [`App::set_tick`], or to set up measurement that must run
/// alongside the frames. `configure` runs under the app's root owner, so the
/// effects, memos and timers it creates live as long as the app.
///
/// Platform-specific:
///
/// - **Web:** the window is a canvas appended to the page's body, at
///   [`WindowOptions::size`] unless the page's style sheet sizes it with
///   `!important`, and it follows the size the page gives it. With
///   [`WindowOptions::web_canvas`], the window draws into that canvas of the
///   page instead, at the size the page gives it. The loop runs
///   on the browser's own event loop, so this returns `Ok(())` as soon as
///   the loop is started, before the window opens. Only
///   failures before that point, such as a translucent literal clear color,
///   come back as an error; a failure later in the run stops the loop
///   without a way to report it.
///
/// # Errors
///
/// Returns [`PlatformError::ClearColor`] when [`WindowOptions::clear_color`]
/// is a translucent literal, checked before the event loop is created,
/// [`PlatformError::WebCanvas`] on the web when
/// [`WindowOptions::web_canvas`] names no canvas of the page, also checked
/// before then, [`PlatformError::Renderer`] when the [`WindowOptions::renderer`] choice
/// or its environment override cannot be used, and otherwise the same errors
/// as [`run`].
///
/// # Examples
///
/// ```no_run
/// use smudge_core::geometry::{Color, Size};
/// use smudge_core::reactive::{self, prelude::*};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_platform::{WindowOptions, run_with};
///
/// let (color, set_color) = reactive::signal_local(Color::BLACK);
/// run_with(
///     WindowOptions {
///         title: String::from("Smudge"),
///         size: Size {
///             width: 320.0,
///             height: 200.0,
///         },
///         clear_color: Color::WHITE.into(),
///         ..WindowOptions::default()
///     },
///     move || panel().width(px(120.0)).background(move || color.get().into()),
///     move |app| {
///         let mut dark = false;
///         app.set_tick(move |_| {
///             dark = !dark;
///             set_color.set(if dark { Color::BLACK } else { Color::WHITE });
///         });
///     },
/// )?;
/// # Ok::<(), smudge_platform::PlatformError>(())
/// ```
pub fn run_with<E: IntoElement + 'static>(
    options: WindowOptions,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    let (event_loop, platform) = prepare(options, build, Box::new(configure))?;
    launch(event_loop, platform)
}

/// Opens a window that drives a script once per frame attempt after its initial
/// layout. The two callbacks receive the same zero-based attempt number.
/// `before` can dispatch input through [`App::handle_event`]. `after` sees the
/// frame's statistics immediately after rendering and presentation, or a
/// `None` present when the renderer skipped it. Returning
/// [`std::ops::ControlFlow::Break`] ends the run.
///
/// The initial layout does not call either callback. The existing window
/// hooks and present limit, if supplied, still have their ordinary behavior.
/// A render error stops the window without calling `after`. Closing the
/// window stops the script before any queued redraw runs. After a successful
/// present the next active scripted attempt is requested immediately.
///
/// # Errors
///
/// Returns the same setup and runtime errors as [`run_with`].
///
/// ```no_run
/// use smudge_core::widget::panel;
/// use smudge_platform::{WindowOptions, run_with_frame_script};
/// use std::ops::ControlFlow;
///
/// run_with_frame_script(
///     WindowOptions::default(), panel, |_| {}, |_, _| {},
///     |_, _, _| ControlFlow::Break(()),
/// )?;
/// # Ok::<(), smudge_platform::PlatformError>(())
/// ```
pub fn run_with_frame_script<E: IntoElement + 'static>(
    options: WindowOptions,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
    before: impl FnMut(u64, &mut App) + 'static,
    after: impl FnMut(u64, &FrameStats, Option<PresentStats>) -> ScriptFlow<()> + 'static,
) -> Result<(), PlatformError> {
    let (event_loop, mut platform) = prepare(options, build, Box::new(configure))?;
    platform.script = Some(FrameScript {
        before: Box::new(before),
        after: Box::new(after),
        next: 0,
        finished: false,
    });
    launch(event_loop, platform)
}

/// Opens a window whose root `view` builds from `state`, and runs frames
/// until the window closes.
///
/// This is the entry point an app uses for hot reload. The window takes
/// `state` before it opens and keeps it for as long as it may build the root
/// again, and every build calls `view` with it. The state is created once,
/// outside every build, so the signals it holds keep their values when the
/// root is built again. Signals, effects and timers that `view` creates
/// belong to the build. A binding that needs a signal from the state after
/// the build clones it out, as with any build.
///
/// With the `hot-reload` feature on Linux, an app started by a patch builder
/// that set the `SMUDGE_HOT_SOCKET` environment variable applies every patch
/// the builder sends, on the thread that runs the window, between two
/// events. After each one, the window remounts its root through the patched
/// `view` with [`App::remount`] and redraws, so the root shows the new code
/// and every closure the build creates is fresh, while the state keeps its
/// values. A `thread_local!` of a crate the patch rebuilt restarts from its
/// initial value in the patched code, so keep what must survive in the
/// state. A patch that arrives before the window opens or while it closes
/// is refused, and the builder is told so. Without the variable the app
/// never looks for a builder. Without the feature, or on other targets, this
/// is [`run`] with a build that calls `view` once, and no patching code is
/// compiled in.
///
/// `view` is a function pointer rather than a closure, because a patch maps
/// functions, and the state it would capture is the `state` argument
/// instead. The view returns an [`AnyElement`], which any element turns
/// into with [`IntoElement::into_any`], so a patch that changes the view's
/// outermost widget keeps its signature. Changes above the view, such as to
/// `main` or to the [`WindowOptions`], need a restart.
///
/// A patch must leave the state type alone, because the state was built by
/// the code before the patch, and patched code that reads it with another
/// layout is undefined behavior. The rule covers every type the state's
/// values reach, such as the item type of an `RwSignal<Vec<Todo>>`.
/// `cargo smudge dev` reads the layout of the state type and of every type
/// it reaches from the debug information of the running binary and of the
/// patch, and refuses a patch that changed any of them, naming the type,
/// until the layout is restored or the app restarts. It cannot see a type
/// the state holds only behind a trait object, such as a `Box<dyn Any>`, so
/// a change to such a type still needs a restart. The window's guard is
/// a second line of defense: before it runs a patched view, it compares the
/// size, the alignment and the name of the state type as the patch sees it
/// with the original's, and keeps the view it has when they differ or when
/// the patch no longer uses the type. It reports the change on standard
/// error and to the builder, as one that needs a restart. On its own, the
/// guard cannot see a change that keeps all three, such as two fields of
/// one size swapped, and it sees only the state type itself.
///
/// A patch must also keep the view's parameters and return type. Symbol
/// names do not record a function's signature, so neither the table nor the
/// guard can tell a view whose signature changed, and calling it is
/// undefined behavior. The wire format therefore requires a builder to leave
/// out every function whose signature changed and to report a change to the
/// view's signature as one that needs a restart.
///
/// # Errors
///
/// Returns the same errors as [`run`].
///
/// # Panics
///
/// Panics when `view` panics, in the first build or in a remount after a
/// patch.
///
/// # Examples
///
/// ```no_run
/// use smudge_core::element::{AnyElement, IntoElement};
/// use smudge_core::geometry::Color;
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_platform::{WindowOptions, run_view};
///
/// struct State {
///     width: RwSignal<f32>,
/// }
///
/// fn view(state: &State) -> AnyElement {
///     let width = state.width.clone();
///     panel()
///         .width(move || px(width.get()))
///         .height(px(40.0))
///         .background(Color::BLACK)
///         .into_any()
/// }
///
/// run_view(
///     WindowOptions {
///         title: String::from("Smudge"),
///         ..WindowOptions::default()
///     },
///     State {
///         width: RwSignal::new(120.0),
///     },
///     view,
/// )?;
/// # Ok::<(), smudge_platform::PlatformError>(())
/// ```
pub fn run_view<S: 'static>(
    options: WindowOptions,
    state: S,
    view: fn(&S) -> AnyElement,
) -> Result<(), PlatformError> {
    run_view_with(options, state, view, |_| {})
}

/// Opens a window whose root `view` builds from `state`, and runs frames
/// until the window closes, like [`run_view`], and hands the app to
/// `configure` once after the first build mounted and before the first
/// frame.
///
/// Use the `configure` step to install what must outlive the builds: a
/// per-frame driver with [`App::set_tick`], a timer with
/// `smudge_core::timer::every`, or measurement that runs alongside the
/// frames. Closures created there are never rebuilt, so a patch carries
/// them over through the wrappers that the facade's `smudge::hot` module
/// adds. The values they capture keep the layout they were built with, and
/// a patch builder checks only the state's types, so a change to the type
/// of a value created in `main` or in `configure` needs a restart.
///
/// With the `hot-reload` feature on Linux, a patch remounts the root
/// through the patched `view` under the same rules as [`run_view`], and the
/// closures `configure` created keep their state and run the patched code.
/// Everywhere else this is [`run_with`] with the `view` as the build.
///
/// # Errors
///
/// Returns the same errors as [`run`].
///
/// # Panics
///
/// Panics when `view` or `configure` panics, in the first build or in a
/// remount after a patch.
///
/// # Examples
///
/// ```no_run
/// use std::time::Duration;
///
/// use smudge_core::element::{AnyElement, IntoElement};
/// use smudge_core::geometry::Color;
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::timer::every;
/// use smudge_core::widget::panel;
/// use smudge_platform::{WindowOptions, run_view_with};
///
/// struct State {
///     ticks: RwSignal<u32>,
/// }
///
/// fn view(state: &State) -> AnyElement {
///     let ticks = state.ticks.clone();
///     panel()
///         .child(smudge_text::label(move || {
///             format!("{} ticks", ticks.get())
///         }))
///         .into_any()
/// }
///
/// let ticks = RwSignal::new(0);
/// run_view_with(
///     WindowOptions {
///         title: String::from("Smudge"),
///         ..WindowOptions::default()
///     },
///     State {
///         ticks: ticks.clone(),
///     },
///     view,
///     |_app| {
///         every(Duration::from_secs(1), move || {
///             ticks.update(|ticks| *ticks += 1);
///         })
///         .detach();
///     },
/// )?;
/// # Ok::<(), smudge_platform::PlatformError>(())
/// ```
pub fn run_view_with<S: 'static>(
    options: WindowOptions,
    state: S,
    view: fn(&S) -> AnyElement,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    #[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
    {
        run_with(options, move || view(&state), configure)
    }
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    {
        let state = Rc::new(state);
        let first = Rc::clone(&state);
        // Patches are applied only once the window is open, so the first
        // build runs the view as the binary was built.
        let (event_loop, mut platform) =
            prepare(options, move || view(&first), Box::new(configure))?;
        platform.remount = Some(Box::new(move |app| {
            let view = crate::hot::current(view)?;
            Ok(app.remount(|| view(&state)))
        }));
        let proxy = platform.proxy.clone();
        // The receiver's thread is left to run until the process ends, since
        // it waits on the builder's socket. A patch the closed loop does not
        // take is dropped, which answers it as failed.
        let reporter = proxy.clone();
        let _receiver = crate::hot::start(
            move |patch| {
                let _ = proxy.send_event(PlatformEvent::HotPatch(patch));
            },
            move |build| {
                let _ = reporter.send_event(PlatformEvent::HotBuild(build));
            },
            view as usize,
            crate::hot::state_probe::<S>(),
        );
        launch(event_loop, platform)
    }
}

/// Checks the options, then creates the event loop and the state it drives.
fn prepare<E, B>(
    options: WindowOptions,
    build: B,
    configure: Configure,
) -> Result<(EventLoop<UserEvent>, Platform<E, B>), PlatformError>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    if matches!(options.clear_color, ColorValue::Literal(color) if !color.is_opaque()) {
        return Err(PlatformError::ClearColor);
    }
    let renderer = options.renderer.with_env_override()?;
    #[cfg(not(target_family = "wasm"))]
    let desktop_theme = Locations::from_env(|key| std::env::var_os(key));
    #[cfg(target_arch = "wasm32")]
    let canvas = options.web_canvas.as_deref().map(web_canvas).transpose()?;

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(PlatformError::EventLoop)?;
    let proxy = event_loop.create_proxy();
    let platform = Platform {
        renderer,
        #[cfg(not(target_family = "wasm"))]
        desktop_theme: Some(desktop_theme),
        options,
        build: Some(build),
        configure: Some(configure),
        script: None,
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        remount: None,
        state: None,
        error: None,
        proxy,
        #[cfg(target_arch = "wasm32")]
        canvas,
    };
    Ok((event_loop, platform))
}

/// Finds the page's `<canvas>` element with the id `id`.
#[cfg(target_arch = "wasm32")]
fn web_canvas(id: &str) -> Result<web_sys::HtmlCanvasElement, PlatformError> {
    use wasm_bindgen::JsCast;

    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(id))
        .and_then(|element| element.dyn_into().ok())
        .ok_or_else(|| PlatformError::WebCanvas(id.to_owned()))
}

/// Runs `platform` on `event_loop` until the window closes.
fn launch<E, B>(
    event_loop: EventLoop<UserEvent>,
    // The web loop takes the state by value, so nothing mutates it here.
    #[cfg_attr(target_arch = "wasm32", allow(unused_mut))] mut platform: Platform<E, B>,
) -> Result<(), PlatformError>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    // The web loop runs on the browser's own event loop and never runs to
    // completion, so it is started and can no longer return an error. A
    // failure after it started only stops the run.
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(web::WebPlatform::new(platform));
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        event_loop
            .run_app(&mut platform)
            .map_err(PlatformError::EventLoop)?;
        match platform.error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// The state the event loop drives.
struct Platform<E, B>
where
    E: IntoElement,
    B: FnOnce() -> E,
{
    /// The renderer the window presents with, after the environment override.
    renderer: RendererChoice,
    /// Theme locations resolved before the app can change its working directory.
    #[cfg(not(target_family = "wasm"))]
    desktop_theme: Option<Locations>,
    /// The settings the window opens with.
    options: WindowOptions,
    /// The element to mount, until the window first appears.
    build: Option<B>,
    /// The caller's setup, run once the app exists.
    configure: Option<Configure>,
    /// A frame script waiting for the window to open.
    script: Option<FrameScript>,
    /// What rebuilds the root after a hot patch, when the app was started
    /// through [`run_view`].
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    remount: Option<Remount>,
    /// The window, its app and its renderer, once the window exists.
    state: Option<WindowState>,
    /// The first error that stopped the run.
    error: Option<PlatformError>,
    /// The sender that messages from other threads and the accessibility
    /// adapter post their events through.
    proxy: winit::event_loop::EventLoopProxy<UserEvent>,
    /// The page's canvas the window draws into, when
    /// [`WindowOptions::web_canvas`] named one.
    #[cfg(target_arch = "wasm32")]
    canvas: Option<web_sys::HtmlCanvasElement>,
}

/// The setup a caller hands to [`run_with`], boxed so the platform state does
/// not become generic over it.
type Configure = Box<dyn FnOnce(&mut App)>;

type BeforeFrame = dyn FnMut(u64, &mut App);
type AfterFrame = dyn FnMut(u64, &FrameStats, Option<PresentStats>) -> ScriptFlow<()>;

struct FrameScript {
    before: Box<BeforeFrame>,
    after: Box<AfterFrame>,
    next: u64,
    finished: bool,
}

impl FrameScript {
    fn begin(&mut self, initialized: bool, app: &mut App) -> Option<u64> {
        if !initialized || self.finished {
            return None;
        }
        let step = self.next;
        (self.before)(step, app);
        Some(step)
    }

    fn complete(&mut self, step: u64, stats: &FrameStats, present: Option<PresentStats>) {
        self.finished = (self.after)(step, stats, present).is_break();
        self.next = step.saturating_add(1);
    }
}

fn request_immediate_redraw(
    presented: bool,
    below_frame_limit: bool,
    script: Option<&FrameScript>,
) -> bool {
    presented && script.map_or(below_frame_limit, |script| !script.finished)
}

/// The refresh period of a display whose rate is unknown.
const DEFAULT_PERIOD: Duration = Duration::from_nanos(16_666_667);

/// How far apart a window starts frames it cannot show, when only a present
/// would pace them. A browser paces every frame.
const UNSHOWN_PERIOD: Option<Duration> = if cfg!(target_arch = "wasm32") {
    None
} else {
    Some(DEFAULT_PERIOD)
};

/// When the window presents its next frame, and what counts as one.
struct Pacing {
    /// Whether the window has pixels to present to.
    ///
    /// A window without them, such as a minimized one, still runs its app's
    /// frames, but presents and counts none until it has an extent again.
    drawable: bool,
    /// How many frames to present before the window closes.
    frame_limit: Option<u64>,
    /// How many frames the window has presented.
    frames_presented: u64,
    /// How far apart the frames of an app that keeps itself awake are
    /// started, or `None` when the window system paces them itself.
    ///
    /// On Wayland the window asks for a frame callback before each present,
    /// so a redraw request waits for the compositor, and on the web the
    /// browser runs a redraw at its animation frame. Other window systems
    /// redraw as soon as asked, so an app with a tick would draw as fast as
    /// the CPU allows and the window spaces its frames by the display's
    /// refresh period instead.
    frame_period: Option<Duration>,
    /// When the next frame of an app that keeps itself awake is due, or the
    /// next attempt at a missed present, while the window waits for it.
    next_frame: Option<Instant>,
    /// Whether the window is covered, so its app's frames run without asking
    /// the GPU surface for a texture, and none is presented or counted.
    ///
    /// The window system reporting the window visible ends this. So do a
    /// resize and the window gaining the focus, in case that report never
    /// comes.
    covered: bool,
    /// Whether the last frame never reached the window, which then shows
    /// older content until a present succeeds.
    owed: bool,
    /// How many attempts in a row the surface missed, zero while the window
    /// is covered.
    misses: u32,
}

impl Pacing {
    /// Takes the window's new extent, and returns whether the app has to
    /// take it too and repaint.
    ///
    /// `changed` says whether the extent or the scale differs from the last
    /// one presented at. The first extent after an empty one or while covered
    /// is always taken, because the frames that ran meanwhile were never
    /// shown.
    /// `apply` resizes the presenter.
    fn resize(
        &mut self,
        physical: PhysicalSize<u32>,
        changed: bool,
        apply: impl FnOnce(NonZeroU32, NonZeroU32) -> Result<(), PlatformError>,
    ) -> Result<bool, PlatformError> {
        let (Some(width), Some(height)) = (
            NonZeroU32::new(physical.width),
            NonZeroU32::new(physical.height),
        ) else {
            self.drawable = false;
            self.misses = 0;
            return Ok(false);
        };
        if self.drawable && !self.covered && !changed {
            return Ok(false);
        }
        apply(width, height)?;
        self.drawable = true;
        self.covered = false;
        Ok(true)
    }

    /// Runs `present` when the window has pixels and is not covered, and
    /// counts the frame it presented.
    ///
    /// `present` takes whether the app draws frames on its own, so that a
    /// frame that changed nothing is skipped. That is `driven`, except while
    /// the window owes a frame, which no later empty one may skip.
    fn attempt<T>(
        &mut self,
        driven: bool,
        present: impl FnOnce(bool) -> Result<Attempt<T>, PlatformError>,
    ) -> Result<Option<T>, PlatformError> {
        if !self.drawable || self.covered {
            return Ok(None);
        }
        match present(driven && !self.owed)? {
            Attempt::Presented(frame) => {
                self.frames_presented += 1;
                self.owed = false;
                self.misses = 0;
                Ok(Some(frame))
            }
            Attempt::Skipped => Ok(None),
            #[cfg(any(feature = "gpu", test))]
            Attempt::Missed => {
                self.owed = true;
                self.misses = self.misses.saturating_add(1);
                Ok(None)
            }
            #[cfg(any(feature = "gpu", test))]
            Attempt::Covered => {
                self.cover();
                Ok(None)
            }
        }
    }

    /// Returns whether to ask for the next frame at once, after one started
    /// at `started` and `presented` or not. When a `driven` window has to
    /// wait instead, this records when its next frame is due. For any other
    /// window that missed a present, it records when to attempt it again,
    /// after a wait that doubles with each miss up to about a second.
    fn schedule(
        &mut self,
        presented: bool,
        driven: bool,
        script: Option<&FrameScript>,
        started: Instant,
        now: Instant,
    ) -> bool {
        let below_limit = self.frame_limit.is_some() && !self.reached_limit();
        if request_immediate_redraw(presented, below_limit, script) {
            return true;
        }
        if !driven {
            self.next_frame = self
                .misses
                .checked_sub(1)
                .map(|earlier| now + DEFAULT_PERIOD * (1 << earlier.min(6)));
            return false;
        }
        let shown = self.drawable && !self.owed;
        self.next_frame = self
            .frame_period
            .or(if shown { None } else { UNSHOWN_PERIOD })
            .and_then(|period| next_frame_at(started, period, now));
        self.next_frame.is_none()
    }

    /// Returns when to attempt a missed present again, for a window that
    /// draws no frames on its own.
    fn retry(&self) -> Option<Instant> {
        self.next_frame.filter(|_| self.misses > 0)
    }

    /// Returns whether a missed present is due for its next attempt, which
    /// the caller asks for.
    fn retry_due(&mut self, now: Instant) -> bool {
        let due = wait_decision(self.retry(), now) == WaitDecision::Now;
        if due {
            self.next_frame = None;
        }
        due
    }

    /// Takes the window being covered, which then owes the frame it hides.
    #[cfg(any(feature = "gpu", test))]
    fn cover(&mut self) {
        self.covered = true;
        self.owed = true;
        self.misses = 0;
    }

    /// Takes the window coming back into view, and returns whether it owes a
    /// frame, which the caller asks for.
    #[cfg(any(feature = "gpu", test))]
    fn uncovered(&mut self) -> bool {
        self.covered = false;
        self.misses = 0;
        self.owed
    }

    /// Returns whether the window presented as many frames as it may.
    fn reached_limit(&self) -> bool {
        self.frame_limit
            .is_some_and(|limit| self.frames_presented >= limit)
    }
}

fn script_redraw_allowed(script: Option<&FrameScript>, loop_exiting: bool) -> bool {
    script.is_none_or(|script| !loop_exiting && !script.finished)
}

/// What rebuilds an app's root after a hot patch, or says why the patched
/// view must not run.
#[cfg(all(feature = "hot-reload", target_os = "linux"))]
type Remount = Box<dyn FnMut(&mut App) -> Result<smudge_core::app::Remounted, String>>;

/// How long a window holds its first frame for the desktop's first appearance report.
///
/// Only Linux and the other free desktops need this, where the scheme comes
/// from a watcher thread and arrives after the first frame would. The run
/// loop keeps running meanwhile, so the window's thread never blocks on the
/// bus. A desktop under load, or a portal the bus starts on its first call,
/// answers far later than the usual few milliseconds, and a missed answer
/// costs a light first frame and a visible switch. A machine that has no
/// answer ends the hold at once with the watcher's first report, so the
/// deadline costs only a desktop that answers nothing: a window that shows
/// nothing for this long.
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
const FIRST_FRAME_HOLD: Duration = Duration::from_secs(1);

/// One live window and everything it presents.
struct WindowState {
    /// The browser clipboard shared with the canvas listeners.
    #[cfg(target_arch = "wasm32")]
    browser_clipboard: crate::web_clipboard::BrowserClipboard,
    /// The page and media query callbacks live only as long as this window.
    #[cfg(target_arch = "wasm32")]
    _appearance_listeners: Vec<crate::web_clipboard::Listener>,
    /// The window the surface presents to.
    ///
    /// The shared handle is an `Arc` because the wgpu surface target must be
    /// sendable; everything else in the window stays on the main thread.
    window: Arc<Window>,
    /// The app whose frames the window runs.
    app: App,
    /// Follows desktop sheets for the user's app, never for the devtools panel.
    #[cfg(not(target_family = "wasm"))]
    desktop_theme: DesktopTheme,
    /// The last reported geometry, including the size before maximization.
    geometry: Geometry,
    /// The translator that turns window events into input events.
    translator: EventTranslator,
    /// The window's core Wayland data device for drags and selection.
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
    data_device: Option<WaylandDataDevice>,
    /// The renderer and presentation path the frames go through.
    presenter: Presenter,
    /// What the last present did.
    stats: PresentStats,
    /// Where to publish the statistics, when the caller asked for them.
    stats_handle: Option<PresentStatsHandle>,
    /// The measurement hook to call after every presented frame.
    on_frame: Option<FrameHook>,
    /// The measurement hook to call before every frame.
    on_event: Option<EventHook>,
    /// Pairs scripted input with the resulting frame attempt.
    script: Option<FrameScript>,
    /// Whether the app has run a frame. The event hook waits for that, since
    /// a real event cannot arrive before the app has drawn once, and a hit
    /// test before the first layout has no rectangles to hit.
    rendered: bool,
    /// When the hold on the first frame ends, while the window waits for the
    /// desktop's first appearance report, or `None` when nothing is
    /// held. A follower holds its first frame so that a dark desktop sees
    /// no light frame first.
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
    first_frame_hold: Option<Instant>,
    /// Whether the window still waits on X11 to be shown until the hold on
    /// its first frame ends, and whether to maximize it right after. A
    /// mapped X11 window with no frame sits on screen unpainted.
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
    show_after_hold: Option<bool>,
    /// Whether the watcher of the system's reduced-motion setting runs.
    motion_watcher_started: bool,
    /// When the window presents, and how many frames it has presented.
    pacing: Pacing,
    /// The number of physical pixels per logical pixel the app last used.
    scale: f32,
    /// The window's size in physical pixels when the app last used it.
    physical: (u32, u32),
    /// The IME area the window last reported, in logical pixels, or `None`
    /// while no widget reports one.
    ime_area: Option<Rect>,
    /// The scale the IME area was last reported under. The window system
    /// turns the area into physical pixels with the scale of the moment, so
    /// an unchanged logical area is reported again after a scale change.
    ime_scale: f32,
    /// What the text the window last reported to the input method was for.
    ime_purpose: smudge_core::input::ImePurpose,
    /// Whether the window system ignores the purpose of the text, so a
    /// password field keeps the input method off instead.
    ime_off_for_passwords: bool,
    /// Whether the window currently accepts input method input.
    ime_allowed: bool,
    /// Whether the input method stays off until the next frame, after a
    /// remount replaced the text field a composition belonged to.
    ime_held: bool,
    /// The cursor icon the window last showed. The window asks for the icon
    /// only when it changes, so a hover that crosses nodes which show the
    /// same look costs no call into the window system.
    cursor: CursorIcon,
    /// Whether the window last showed the cursor.
    cursor_visible: bool,
    /// Whether the window last locked the pointer for the app.
    pointer_locked: bool,
    /// The devtools overlay, its app, and where input goes.
    #[cfg(feature = "_devtools")]
    devtools: crate::devtools::Devtools,
    /// Whether the overlay was shown or hidden since the last frame, which
    /// the next frame presents even when nothing in it changed.
    #[cfg(feature = "_devtools")]
    toggled: bool,
    /// A signal write can wake a binding before the tree sees its work.
    /// Accessibility waits for that frame and the devtools record it.
    #[cfg(any(
        feature = "_devtools",
        all(feature = "a11y", not(target_arch = "wasm32"))
    ))]
    app_woke: Rc<std::cell::Cell<bool>>,
    /// The bridge that maps the app's accessibility projection onto the
    /// platform's, when the platform builds with accessibility.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    adapter: accesskit_winit::Adapter,
    /// Advances synchronously when a reader requests its initial tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    reader_generation: Arc<AtomicUsize>,
    /// The projection that builds the updates the adapter sends.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    a11y: smudge_a11y::Projection,
    /// Pending accessibility delivery for the current reader.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    delivery: A11yDelivery,
}

impl<E, B> Platform<E, B>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    /// Creates the window, its app and its presentation path.
    fn create(&mut self, event_loop: &ActiveEventLoop) -> Result<WindowState, PlatformError> {
        let display = event_loop
            .display_handle()
            .ok()
            .map(|handle| handle.as_raw());
        let wayland = matches!(display, Some(RawDisplayHandle::Wayland(_)));
        let x11 = matches!(
            display,
            Some(RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_))
        );
        let position = if wayland || cfg!(target_arch = "wasm32") {
            None
        } else {
            self.options.position.and_then(|position| {
                restore_position(
                    position,
                    event_loop.available_monitors().map(|monitor| {
                        (monitor.position(), monitor.size(), monitor.scale_factor())
                    }),
                )
            })
        };
        let attributes = Window::default_attributes().with_title(self.options.title.clone());
        #[cfg(target_arch = "wasm32")]
        let page_canvas = self.canvas.take();
        #[cfg(target_arch = "wasm32")]
        let sized_by_page = page_canvas.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        let sized_by_page = false;
        let attributes = if sized_by_page {
            attributes
        } else {
            attributes.with_inner_size(LogicalSize::new(
                f64::from(self.options.size.width),
                f64::from(self.options.size.height),
            ))
        };
        let attributes = attributes
            .with_decorations(self.options.decorations)
            .with_maximized(wayland && self.options.maximized)
            .with_window_icon(self.options.icon.as_ref().and_then(window_icon))
            // The accessibility adapter must be attached before the window is
            // shown, so the window starts hidden and is shown once the
            // adapter is attached, or on X11 once the hold on its first
            // frame ends.
            .with_visible(false);
        #[cfg(not(target_os = "macos"))]
        let attributes = match position {
            Some(position) => attributes.with_position(position),
            None => attributes,
        };
        let attributes = match self.options.min_size {
            Some(size) => attributes.with_min_inner_size(LogicalSize::new(
                f64::from(size.width),
                f64::from(size.height),
            )),
            None => attributes,
        };
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        let attributes = match self.options.app_id.clone() {
            Some(app_id) => with_app_name(attributes, app_id),
            None => attributes,
        };
        // A web window draws into a canvas, which the page shows only once it
        // is part of the document.
        #[cfg(target_arch = "wasm32")]
        let attributes = {
            use winit::platform::web::WindowAttributesExtWebSys;
            match page_canvas {
                Some(canvas) => attributes.with_canvas(Some(canvas)),
                None => attributes.with_append(true),
            }
        };
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(PlatformError::Window)?,
        );
        crate::handle::opened(&window);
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
        let created = Instant::now();
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        let (adapter, reader_generation) = {
            let generation = Arc::new(AtomicUsize::new(0));
            let handler = A11yHandler {
                window_id: window.id(),
                generation: Arc::clone(&generation),
                proxy: self.proxy.clone(),
            };
            let adapter = accesskit_winit::Adapter::with_direct_handlers(
                event_loop,
                &window,
                handler.clone(),
                handler.clone(),
                handler,
            );
            (adapter, generation)
        };
        // On macOS the creation attribute positions the content, not the frame.
        #[cfg(target_os = "macos")]
        if let Some(point) = self.options.position.filter(|_| position.is_some()) {
            window.set_outer_position(LogicalPosition::new(f64::from(point.x), f64::from(point.y)));
        }
        let mut restore_size = self.options.size;
        if let Some(min) = self.options.min_size {
            restore_size.width = restore_size.width.max(min.width);
            restore_size.height = restore_size.height.max(min.height);
        }
        let mut geometry = observe_size(
            Geometry::default().with_size(restore_size),
            window.inner_size(),
            window.scale_factor() as f32,
            window.is_maximized(),
        );
        let maximize = self.options.maximized && !wayland && !cfg!(target_arch = "wasm32");
        // Attach accessibility before maximizing on Windows, where the
        // maximize call can itself show the window. X11 maximizes only a
        // mapped window, and shows the window once it is known whether its
        // first frame is held.
        if maximize && !x11 {
            window.set_maximized(true);
        }
        if !x11 {
            window.set_visible(true);
        }
        geometry.maximized = window.is_maximized();
        let scale = window.scale_factor() as f32;
        let physical = window.inner_size();
        geometry.position = window_position(&window, scale);
        let build = self
            .build
            .take()
            .expect("the window is created only once, so its element is still waiting");
        let mut app = App::new(
            AppConfig {
                viewport: logical_size(physical, scale),
                scale,
                clear_color: self.options.clear_color,
                repaint: self.options.repaint,
            },
            build,
        );
        #[cfg(not(target_family = "wasm"))]
        let desktop_theme = DesktopTheme::start(
            self.desktop_theme
                .take()
                .expect("the window takes its theme locations only once"),
            &mut app,
            #[cfg(target_os = "linux")]
            {
                let proxy = self.proxy.clone();
                move || {
                    let _ = proxy.send_event(PlatformEvent::DesktopThemeChanged);
                }
            },
        );
        app.set_window_state(geometry);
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
        let data_device = {
            let proxy = self.proxy.clone();
            WaylandDataDevice::open(&window, move || {
                let _ = proxy.send_event(PlatformEvent::WaylandDataDevice);
            })
        };
        #[cfg(not(target_arch = "wasm32"))]
        app.set_clipboard(
            crate::clipboard::open(|| {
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
                return data_device.as_ref().map(WaylandDataDevice::clipboard);
                #[cfg(not(all(
                    unix,
                    not(any(
                        target_os = "redox",
                        target_family = "wasm",
                        target_os = "android",
                        target_os = "ios",
                        target_os = "macos"
                    ))
                )))]
                None
            })
            .unwrap_or_else(|| Box::new(MemoryClipboard::default())),
        );
        #[cfg(target_arch = "wasm32")]
        let browser_clipboard = crate::web_clipboard::BrowserClipboard::default();
        #[cfg(target_arch = "wasm32")]
        app.set_clipboard(Box::new(browser_clipboard.clone()));
        if let Some(configure) = self.configure.take() {
            app.configure(configure);
        }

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
        let first_frame_hold = Some(created + FIRST_FRAME_HOLD);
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
        let show_after_hold = x11.then_some(maximize);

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
        {
            let proxy = self.proxy.clone();
            crate::color_scheme::start(move |report| {
                let _ = proxy.send_event(PlatformEvent::AppearanceChanged(report));
            });
        }

        let motion_watcher_started = app.wants_system_reduced_motion();
        if motion_watcher_started {
            watch_reduced_motion(&mut app, &self.proxy);
        }

        #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
        app.set_system_color_scheme(window.theme().map(color_scheme));
        #[cfg(target_arch = "wasm32")]
        let appearance_listeners = web_appearance::watch(&mut app, &self.proxy);

        // A message from another thread posts a wake through the proxy, so a
        // sending thread never polls and the window never does either.
        let proxy = self.proxy.clone();
        app.set_remote_waker(move || {
            let _ = proxy.send_event(PlatformEvent::Wake);
        });

        let (width, height) = app.surface_size();
        let presenter = create_presenter(
            &window,
            self.renderer,
            width,
            height,
            self.options.show_damage,
        )?;
        #[cfg(feature = "gpu")]
        if let (Some(handle), Some(summary)) =
            (self.options.stats.as_ref(), presenter.adapter_summary())
        {
            handle.set_adapter(summary);
        }

        let weak = Arc::downgrade(&window);
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        let app_woke = Rc::new(std::cell::Cell::new(false));
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        let woke = Rc::clone(&app_woke);
        app.set_wake_callback(move || {
            #[cfg(any(
                feature = "_devtools",
                all(feature = "a11y", not(target_arch = "wasm32"))
            ))]
            woke.set(true);
            if let Some(window) = weak.upgrade() {
                window.request_redraw();
            }
        });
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
        if first_frame_hold.is_none() {
            window.request_redraw();
        }
        #[cfg(not(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        )))]
        window.request_redraw();

        // Some backends send no focus event for a window that starts without
        // the input focus, so the state is seeded before the first frame.
        app.handle_event(InputEvent::WindowFocus(window.has_focus()));

        #[cfg(feature = "_devtools")]
        let mut presenter = presenter;
        #[cfg(feature = "_devtools")]
        let devtools = {
            let mut devtools =
                crate::devtools::Devtools::new(&mut app, logical_size(physical, scale), scale);
            devtools.start_repaint(self.options.repaint);
            let weak = Arc::downgrade(&window);
            devtools.set_wake(move || {
                if let Some(window) = weak.upgrade() {
                    window.request_redraw();
                }
            });
            presenter.set_overlay(devtools.is_open());
            // The devtools learn the window's focus as the app did above,
            // so a window that opens unfocused stays so on both sides.
            devtools.dispatch(&mut app, InputEvent::WindowFocus(window.has_focus()));
            devtools
        };

        let frame_period = frame_period(&window);
        Ok(WindowState {
            window,
            app,
            #[cfg(not(target_family = "wasm"))]
            desktop_theme,
            #[cfg(target_arch = "wasm32")]
            browser_clipboard,
            #[cfg(target_arch = "wasm32")]
            _appearance_listeners: appearance_listeners,
            geometry,
            translator: EventTranslator::new(),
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
            data_device,
            presenter,
            stats: PresentStats::default(),
            stats_handle: self.options.stats.clone(),
            on_frame: self.options.on_frame.take(),
            on_event: self.options.on_event.take(),
            script: self.script.take(),
            rendered: false,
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
            first_frame_hold,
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
            show_after_hold,
            motion_watcher_started,
            pacing: Pacing {
                drawable: physical.width > 0 && physical.height > 0,
                frame_limit: self.options.frame_limit,
                frames_presented: 0,
                frame_period,
                next_frame: None,
                covered: false,
                owed: false,
                misses: 0,
            },
            scale,
            physical: (physical.width, physical.height),
            ime_area: None,
            ime_scale: scale,
            ime_purpose: smudge_core::input::ImePurpose::Normal,
            ime_off_for_passwords: ime_off_for_passwords(event_loop),
            ime_allowed: false,
            ime_held: false,
            cursor: CursorIcon::Default,
            cursor_visible: true,
            pointer_locked: false,
            #[cfg(feature = "_devtools")]
            devtools,
            #[cfg(feature = "_devtools")]
            toggled: false,
            #[cfg(any(
                feature = "_devtools",
                all(feature = "a11y", not(target_arch = "wasm32"))
            ))]
            app_woke,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            adapter,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            reader_generation,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            a11y: smudge_a11y::Projection::new(self.options.title.clone()),
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            delivery: A11yDelivery::default(),
        })
    }

    /// Changes the size and the scale the app and the renderer work at.
    fn resize(&mut self, physical: PhysicalSize<u32>, scale: f64) -> Result<(), PlatformError> {
        let Some(state) = self.state.as_mut() else {
            return Ok(());
        };
        let scale = scale as f32;
        state.geometry = observe_size(state.geometry, physical, scale, state.window.is_maximized());
        state.app.set_window_state(state.geometry);
        if !scale.is_finite() || scale <= 0.0 {
            return Ok(());
        }
        let changed = state.scale != scale || state.physical != (physical.width, physical.height);

        // The app learns the new viewport only after the presenter took the
        // new size, so a failed resize leaves the presenter and the app
        // consistent at the old size instead of an app whose next frame
        // reaches past the surface it renders onto.
        let presenter = &mut state.presenter;
        if !state.pacing.resize(physical, changed, |width, height| {
            presenter.resize(width, height)
        })? {
            return Ok(());
        }
        state.app.set_viewport(logical_size(physical, scale), scale);
        #[cfg(feature = "_devtools")]
        state
            .devtools
            .set_viewport(logical_size(physical, scale), scale);
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        if state.scale != scale {
            state.delivery.full = true;
        }
        debug_assert_eq!(
            state.app.surface_size(),
            (physical.width, physical.height),
            "the app's surface size must match the resized surface and renderer"
        );
        state.scale = scale;
        state.physical = (physical.width, physical.height);
        state.window.request_redraw();
        Ok(())
    }

    /// Runs one frame and presents it.
    ///
    /// When an [`WindowOptions::on_event`] hook is set, it injects its input
    /// first, so the frame shows it, and the run draws frames back to back
    /// like a run whose app has a tick. The first frame gets no injection:
    /// nothing real arrives before the app has drawn once, and a hit test
    /// before the first layout has no rectangles to hit.
    fn redraw(&mut self, loop_exiting: bool) -> Result<(), PlatformError> {
        let Some(state) = self.state.as_mut() else {
            return Ok(());
        };
        if !script_redraw_allowed(state.script.as_ref(), loop_exiting) {
            return Ok(());
        }
        // A held first frame paints nothing. The hold ends at the watcher's
        // first report or at its deadline, and both ask for the first frame.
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
        if state.first_frame_hold.is_some() {
            return Ok(());
        }
        if !state.motion_watcher_started && state.app.wants_system_reduced_motion() {
            state.motion_watcher_started = true;
            watch_reduced_motion(&mut state.app, &self.proxy);
        }
        if state.rendered
            && let Some(on_event) = &state.on_event
        {
            (on_event)(&mut state.app);
        }
        let script_step = state
            .script
            .as_mut()
            .and_then(|script| script.begin(state.rendered, &mut state.app));
        let paced = state.app.has_tick() || state.on_event.is_some() || state.script.is_some();
        let driven = paced || state.is_animating();
        // A frame the overlay alone asked for records nothing, or recording
        // a frame, which wakes the overlay, would ask for the next.
        #[cfg(feature = "_devtools")]
        let app_wanted =
            state.app_woke.get() || state.app.needs_frame() || paced || state.app.is_animating();
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        state.app_woke.set(false);
        #[cfg(feature = "_devtools")]
        let driven = driven && !std::mem::take(&mut state.toggled);
        #[cfg(feature = "_devtools")]
        state.devtools.apply_switches(&mut state.app);
        let started = Instant::now();
        state.pacing.next_frame = None;
        let output = state.app.frame();
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        let woke_during_frame = state.app_woke.get();
        state.rendered = true;
        #[cfg(feature = "_devtools")]
        if state.devtools.is_open() {
            let now = Instant::now();
            if app_wanted {
                state.devtools.show_damage(output.damage, now);
            }
            state.devtools.fade(now);
        }
        // Timed apart, so the app's statistics never count the overlay.
        #[cfg(feature = "_devtools")]
        let overlay_start = Instant::now();
        #[cfg(feature = "_devtools")]
        let over = state.devtools.is_open().then(|| state.devtools.app.frame());
        #[cfg(feature = "_devtools")]
        let overlay_frame = overlay_start.elapsed();
        #[cfg(not(feature = "_devtools"))]
        let over: Option<FrameOutput<'_>> = None;
        let presenter = &mut state.presenter;
        let presented = state.pacing.attempt(driven, |driven| {
            presenter.render_and_present(&output, over.as_ref(), driven)
        })?;
        let script = script_step.zip(state.script.as_mut());
        let handle = state.stats_handle.as_ref();
        let presenter = &mut state.presenter;
        observe_frame_attempt(
            script,
            state.app.stats(),
            presented.map(|(frame, _)| frame),
            |frame| {
                if let Some(handle) = handle {
                    handle.store(frame.stats, presenter.raster_pixels(frame));
                }
            },
        );
        #[cfg(feature = "_devtools")]
        if let Some((_, overlay_draw)) = presented {
            state.devtools.timing = crate::devtools::OverlayTiming {
                frame: overlay_frame,
                draw: overlay_draw,
            };
        }
        #[cfg(feature = "_devtools")]
        if state.devtools.is_open() {
            state.devtools.capture_app_theme(&state.app);
            let paced = paced || state.is_animating();
            if app_wanted {
                state.devtools.record(
                    frame_record(state.app.stats(), presented.map(|(frame, _)| frame.stats)),
                    paced,
                );
            }
            state.devtools.show_bounds(&state.app, paced);
            let refresh = state.devtools.refresh_needed(app_wanted);
            state.devtools.inspect(&state.app, paced, refresh);
            state.devtools.observe(&state.app, paced, refresh);
            state.devtools.trace(&state.app, Instant::now(), paced);
        }
        let presented = presented.map(|(frame, _)| frame.stats);
        if let Some(stats) = presented {
            state.stats = stats;
            if let Some(on_frame) = &state.on_frame {
                on_frame(state.app.stats().clone(), stats);
            }
        }
        state.update_ime(true);
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        {
            state.apply_window_title();
            state.update_a11y(woke_during_frame, false);
        }
        // A spring the frame set moving keeps the frames coming, and one
        // that arrived in it lets the window go idle. A transition the frame
        // mounted starts the watcher now, before its first motion.
        let driven = paced || state.is_animating();
        if !state.motion_watcher_started && state.app.wants_system_reduced_motion() {
            state.motion_watcher_started = true;
            watch_reduced_motion(&mut state.app, &self.proxy);
        }
        if state.script.is_some() && state.finished() {
            return Ok(());
        }
        if state.pacing.schedule(
            presented.is_some(),
            driven,
            state.script.as_ref(),
            started,
            Instant::now(),
        ) {
            state.window.request_redraw();
        }
        Ok(())
    }

    /// Runs the timers that are due and puts the event loop to sleep until
    /// the next one.
    ///
    /// While the first frame is held for the desktop's color scheme, nothing
    /// of that runs: the window sleeps until the hold ends, at its deadline
    /// or at the report that ends it first, and paints nothing meanwhile.
    ///
    /// An app with a tick, an event hook or a moving spring keeps itself
    /// awake and needs nothing here. Any other app runs its due timers
    /// between frames: one that writes a signal wakes the window through the
    /// app's wake callback, and one that changes nothing draws no frame, so
    /// it never costs a present. A present the surface missed is attempted
    /// again when that is due. The loop then waits until the soonest of
    /// these, or for events when none is left.
    /// A timer that is due again at once, such as one a callback just
    /// scheduled with no delay, asks for a frame, which runs it.
    fn wait_for_timers(&mut self, event_loop: &ActiveEventLoop) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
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
        match hold_decision(state.first_frame_hold, Instant::now()) {
            HoldDecision::Free => {}
            HoldDecision::Until(deadline) => {
                // Nothing of the app runs during the hold: a paced app would
                // sleep past the deadline, and a timer due at once would ask
                // for a redraw the hold answers with nothing.
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                return;
            }
            HoldDecision::Over => {
                state.end_first_frame_hold();
                return;
            }
        }
        if state.driven() {
            let decision = wait_decision(state.pacing.next_frame, Instant::now());
            if decision == WaitDecision::Now {
                state.pacing.next_frame = None;
                state.window.request_redraw();
            }
            event_loop.set_control_flow(frame_flow(decision));
            return;
        }
        if state.pacing.retry_due(Instant::now()) {
            state.window.request_redraw();
        }
        if wait_decision(state.next_deadline(), Instant::now()) == WaitDecision::Now {
            state.run_due_timers();
            if state.needs_frame() {
                state.window.request_redraw();
            }
        }
        let deadline = [state.next_deadline(), state.pacing.retry()]
            .into_iter()
            .flatten()
            .min();
        match wait_decision(deadline, Instant::now()) {
            WaitDecision::Now => state.window.request_redraw(),
            WaitDecision::Until(deadline) => {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
            WaitDecision::Wait => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    /// Records `error` and stops the event loop.
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: PlatformError) {
        if self.error.is_none() {
            self.error = Some(error);
        }
        event_loop.exit();
    }

    /// Applies a hot patch, remounts the root through the patched view and
    /// redraws, then answers the builder and tells the devtools how it went.
    /// With the devtools' "keep the tree" switch on, it applies the patch
    /// without remounting.
    ///
    /// A patch that arrives before the window opens is refused, so the first
    /// build always runs the view as the binary was built. A patch that
    /// arrives once the loop is exiting is refused too, because a close
    /// request or a close command queued before it has ended the app.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    fn hot_patch(&mut self, event_loop: &ActiveEventLoop, patch: crate::hot::Patch) {
        let (Some(state), Some(remount)) = (self.state.as_mut(), self.remount.as_mut()) else {
            patch.refuse("the window is not open yet");
            return;
        };
        if event_loop.exiting() {
            patch.refuse("the app is closing");
            return;
        }
        #[cfg(feature = "_devtools")]
        let keep = state.devtools.keeps_tree();
        #[cfg(not(feature = "_devtools"))]
        let keep = false;
        let started = Instant::now();
        let mut remounted = None;
        let outcome = patch.apply(|| {
            if !keep {
                remounted = Some(remount(&mut state.app)?);
            }
            state.app.run_hot_patch_hooks();
            state.update_ime(false);
            state.window.request_redraw();
            Ok(())
        });
        #[cfg(feature = "_devtools")]
        state.devtools.record_hot(match outcome {
            Ok(()) => smudge_devtools::HotEvent::Applied {
                took: started.elapsed(),
                remounted,
            },
            Err(reason) => smudge_devtools::HotEvent::Refused(reason),
        });
        #[cfg(not(feature = "_devtools"))]
        let _ = (outcome, started, remounted);
    }

    /// Shows in the devtools that the patch builder started a patch or
    /// could not build one.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    fn hot_build(&mut self, build: crate::hot::Build) {
        #[cfg(feature = "_devtools")]
        if let Some(state) = self.state.as_mut() {
            state.devtools.record_hot(match build {
                crate::hot::Build::Started => smudge_devtools::HotEvent::Building,
                crate::hot::Build::Failed(reason) => smudge_devtools::HotEvent::BuildFailed(reason),
            });
        }
        #[cfg(not(feature = "_devtools"))]
        let _ = build;
    }

    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    fn handle_a11y_event(&mut self, generation: usize, event: accesskit_winit::Event) {
        if let Some(state) = self.state.as_mut()
            && event.window_id == state.window.id()
            && state.delivery.event(
                &mut state.app,
                &state.a11y,
                &state.reader_generation,
                generation,
                event.window_event,
            )
            && state.needs_frame()
        {
            state.window.request_redraw();
        }
    }
}

impl<E, B> ApplicationHandler<UserEvent> for Platform<E, B>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match self.create(event_loop) {
            Ok(state) => self.state = Some(state),
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn user_event(
        &mut self,
        // Only a hot patch needs the loop, to tell whether it is exiting.
        #[cfg_attr(
            not(all(feature = "hot-reload", target_os = "linux")),
            allow(unused_variables)
        )]
        event_loop: &ActiveEventLoop,
        event: UserEvent,
    ) {
        match event {
            #[cfg(target_os = "linux")]
            PlatformEvent::DesktopThemeChanged => {
                if let Some(state) = self.state.as_mut()
                    && state.desktop_theme.reload(&mut state.app)
                {
                    state.window.request_redraw();
                }
            }
            PlatformEvent::Wake => {
                if let Some(state) = self.state.as_mut()
                    && state.app.needs_frame()
                {
                    state.window.request_redraw();
                }
            }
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
            PlatformEvent::WaylandDataDevice => {}
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            PlatformEvent::A11y(generation, event) => self.handle_a11y_event(generation, event),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            PlatformEvent::HotPatch(patch) => self.hot_patch(event_loop, patch),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            PlatformEvent::HotBuild(build) => self.hot_build(build),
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
            PlatformEvent::AppearanceChanged(report) => {
                if let Some(state) = self.state.as_mut() {
                    apply_appearance(&mut state.app, report);
                    if state.first_frame_hold.is_some() {
                        state.end_first_frame_hold();
                    } else if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::RefreshAccent => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_accent(web_appearance::accent());
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::ContrastChanged(more) => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_contrast(more);
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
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
            PlatformEvent::ReducedMotionChanged(reduced) => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_reduced_motion(reduced);
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        // The accessibility adapter sees every event before the app does,
        // because it reacts to moves, resizes and focus changes itself.
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        if let Some(state) = self.state.as_mut() {
            state.adapter.process_event(&state.window, &event);
        }
        #[cfg(not(target_family = "wasm"))]
        if let WindowEvent::Focused(true) = &event
            && let Some(state) = self.state.as_mut()
            && state.desktop_theme.focused(&mut state.app)
        {
            state.window.request_redraw();
        }
        #[cfg(feature = "gpu")]
        if let WindowEvent::Focused(true) = &event
            && let Some(state) = self.state.as_mut()
            && state.pacing.uncovered()
        {
            state.window.request_redraw();
        }
        // Windows and macOS announce no change of the reduced-motion setting
        // to the window, so a window that comes back to the front reads it
        // again, which is when a user who changed it returns.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if let WindowEvent::Focused(true) = &event
            && let Some(state) = self.state.as_mut()
            && state.motion_watcher_started
            && let Some(reduced) = crate::reduced_motion::reduced()
        {
            state.app.set_system_reduced_motion(reduced);
        }
        let result = match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                Ok(())
            }
            WindowEvent::Resized(physical) => {
                let scale = self
                    .state
                    .as_ref()
                    .map_or(1.0, |state| state.window.scale_factor());
                self.resize(physical, scale)
            }
            WindowEvent::Moved(physical) => {
                if let Some(state) = self.state.as_mut() {
                    state.geometry.position =
                        desktop_position(physical, state.window.scale_factor() as f32);
                    state.app.set_window_state(state.geometry);
                }
                Ok(())
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(state) = self.state.as_mut() {
                    state.geometry.position = window_position(&state.window, scale_factor as f32);
                    let physical = state.window.inner_size();
                    self.resize(physical, scale_factor)
                } else {
                    Ok(())
                }
            }
            WindowEvent::RedrawRequested => {
                let result = self.redraw(event_loop.exiting());
                if result.is_ok() && self.state.as_ref().is_some_and(WindowState::finished) {
                    event_loop.exit();
                }
                result
            }
            #[cfg(feature = "gpu")]
            WindowEvent::Occluded(covered) => {
                if let Some(state) = self.state.as_mut()
                    && matches!(state.presenter, Presenter::Gpu(_))
                {
                    if covered {
                        state.pacing.cover();
                    } else if state.pacing.uncovered() {
                        state.window.request_redraw();
                    }
                }
                Ok(())
            }
            // The window system reports a theme change on the platforms whose
            // themes are real; the arm is kept off Linux, whose stub would
            // clobber a scheme the settings portal reported.
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            WindowEvent::ThemeChanged(theme) => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_color_scheme(Some(color_scheme(theme)));
                    #[cfg(target_arch = "wasm32")]
                    state.app.set_system_accent(web_appearance::accent());
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
                Ok(())
            }
            // A composition event that arrives while the input method is off
            // belongs to a composition that was dropped, for example one in a
            // text field a remount replaced, and reaches no editor.
            WindowEvent::Ime(Ime::Preedit(..) | Ime::Commit(_))
                if self
                    .state
                    .as_ref()
                    .is_some_and(|state| state.ime_held || !state.ime_allowed) =>
            {
                Ok(())
            }
            other => {
                if let Some(state) = self.state.as_mut() {
                    for input in state.translator.window_event(&other, state.scale) {
                        state.dispatch(input);
                        if state.needs_frame() {
                            state.window.request_redraw();
                        }
                    }
                    state.update_ime(false);
                }
                Ok(())
            }
        };
        // The commands run while the event that queued them is still being
        // handled: the window system honors an interactive move or resize
        // only during the press that started it, and a close must end the
        // loop before the next event reaches the app.
        if let Some(state) = self.state.as_mut() {
            state.apply_window_commands(event_loop);
            state.update_cursor();
        }
        if let Err(error) = result {
            self.fail(event_loop, error);
        }
    }

    /// Hands the pointer's raw motion to the app while a node of it holds
    /// the pointer lock, in the device's units, which the platforms do not
    /// agree on, so it passes them on unscaled.
    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let DeviceEvent::MouseMotion { delta: (x, y) } = event else {
            return;
        };
        if !state.pointer_locked {
            return;
        }
        state.dispatch(InputEvent::PointerMotion {
            delta: smudge_core::geometry::Point {
                x: x as f32,
                y: y as f32,
            },
        });
        if state.needs_frame() {
            state.window.request_redraw();
        }
        state.update_cursor();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_mut() {
            // The end of an event batch is when a run of per-file events with
            // nothing between them is complete and reports.
            if let Some(input) = state.translator.flush_files() {
                state.dispatch(input);
                if state.needs_frame() {
                    state.window.request_redraw();
                }
            }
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
            if let Some(data_device) = state.data_device.as_ref() {
                for input in data_device.poll(|| state.app.wants_file_hover()) {
                    state.dispatch(input);
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
        }
        self.wait_for_timers(event_loop);
        if let Some(state) = self.state.as_mut() {
            state.apply_window_commands(event_loop);
            state.update_cursor();
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            state.update_a11y(state.app_woke.get(), true);
        }
    }
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum A11yWork {
    Idle,
    Publish,
    Redraw,
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
#[derive(Default)]
struct A11yDelivery {
    generation: usize,
    active: bool,
    full: bool,
    /// The current window root, always available after a full update.
    root: Option<accesskit::NodeId>,
    /// The focus last sent to this reader.
    sent: Option<accesskit::NodeId>,
    /// A tentative target, its focus visit and whether its owner changed
    /// again on recheck.
    pending: Option<(accesskit::NodeId, u64, bool)>,
    /// Consecutive frames held while a paint wake settles.
    held: u8,
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl A11yDelivery {
    /// The full tree covers changes from before activation. Announcements
    /// from that time are stale.
    fn activate(app: &mut App) -> Self {
        let _ = app.take_a11y_changes();
        Self {
            active: true,
            full: true,
            ..Self::default()
        }
    }

    /// Starts a reader once, even when a pending update reached the new
    /// reader before its request reached the event loop.
    fn start(&mut self, app: &mut App, generation: usize) -> bool {
        if self.active && self.generation == generation {
            return false;
        }
        *self = Self::activate(app);
        self.generation = generation;
        true
    }

    /// Returns whether the event can have left frame work. Stale requests
    /// must not operate on a later reader's tree.
    fn event(
        &mut self,
        app: &mut App,
        projection: &smudge_a11y::Projection,
        current: &AtomicUsize,
        generation: usize,
        event: accesskit_winit::WindowEvent,
    ) -> bool {
        use accesskit_winit::WindowEvent;
        if generation != current.load(Ordering::Acquire) {
            return false;
        }
        match event {
            WindowEvent::InitialTreeRequested => self.start(app, generation),
            WindowEvent::ActionRequested(request) => {
                if !self.active || generation != self.generation {
                    return false;
                }
                crate::a11y_actions::dispatch(app, projection, request);
                true
            }
            WindowEvent::AccessibilityDeactivated => {
                *self = Self::default();
                false
            }
        }
    }

    /// The initial tree is due at the first frame. After that a paint
    /// wake already requested the next frame. Outside a paced run, give
    /// the binding and a resulting repaint a chance to settle.
    /// Further consecutive wakes count as continuous motion too, whether
    /// they come from timers, queued messages or repeated input.
    fn work(&mut self, app: &App, app_woke: bool, before_wait: bool, driven: bool) -> A11yWork {
        if !self.active || before_wait && app_woke {
            return A11yWork::Idle;
        }
        if !app_woke {
            self.held = 0;
        } else if self.root.is_some() && !driven && self.held < 2 {
            self.held += 1;
            return A11yWork::Idle;
        }
        if !(self.full || self.pending.is_some() || app.has_a11y_changes()) {
            A11yWork::Idle
        } else if before_wait && app.needs_frame() {
            A11yWork::Redraw
        } else {
            A11yWork::Publish
        }
    }

    /// Check the generation while the adapter accepts the update. A reader
    /// that arrived during projection needs its own full tree, even when
    /// the queued activation and deactivation events have not run yet.
    fn accept(
        &mut self,
        current: &AtomicUsize,
        prepared: accesskit::TreeUpdate,
        projection: &mut smudge_a11y::Projection,
        app: &mut App,
        (size, scale): ((u32, u32), f32),
        app_woke: bool,
    ) -> accesskit::TreeUpdate {
        if self.start(app, current.load(Ordering::Acquire)) {
            self.project(projection, app, size, scale, app_woke)
        } else {
            prepared
        }
    }

    fn update(
        &mut self,
        projection: &mut smudge_a11y::Projection,
        app: &mut App,
        size: (u32, u32),
        scale: f32,
        app_woke: bool,
    ) -> Option<accesskit::TreeUpdate> {
        let before = self.sent;
        let update = self.project(projection, app, size, scale, app_woke);
        (before != self.sent || !update.nodes.is_empty() || update.tree.is_some()).then_some(update)
    }

    /// Let the tree and announcements progress while a newly focused
    /// widget might still withdraw itself. A paint wake defers the focus
    /// until the next frame. If that frame invalidates its owner, allow
    /// the resulting binding to run as well. Further invalidations of
    /// the same target are indistinguishable from continuous motion, so
    /// report the target if it still holds focus.
    fn project(
        &mut self,
        projection: &mut smudge_a11y::Projection,
        app: &mut App,
        (width, height): (u32, u32),
        scale: f32,
        app_woke: bool,
    ) -> accesskit::TreeUpdate {
        let full = std::mem::take(&mut self.full);
        let (width, height) = (f64::from(width), f64::from(height));
        let (mut update, invalidated) = if app_woke && self.pending.is_some() {
            projection.update_with_focus_invalidation(app, width, height, scale, full)
        } else {
            (projection.update(app, width, height, scale, full), false)
        };
        if let Some(tree) = &update.tree {
            self.root = Some(tree.root);
        }
        let focus = update.focus;
        let revision = app.focus_revision();
        let previous = self
            .pending
            .take()
            .filter(|&(id, visit, _)| id == focus && visit == revision);
        if app_woke
            && Some(focus) != self.sent
            && Some(focus) != self.root
            && previous.is_none_or(|(_, _, rechecked)| invalidated && !rechecked)
        {
            self.pending = Some((focus, revision, previous.is_some()));
            let valid = self.sent.filter(|&id| {
                let owner = if let Some((owner, index)) = projection.link_target(id) {
                    if index >= app.focus_stops(owner) {
                        return false;
                    }
                    owner
                } else {
                    smudge_core::tree::WidgetId::from_u64(id.0)
                };
                app.is_projected(owner)
                    && !update
                        .nodes
                        .iter()
                        .any(|(node_id, node)| *node_id == id && node.is_disabled())
            });
            if let Some(fallback) = valid.or(self.root) {
                update.focus = fallback;
            }
        }
        self.sent = Some(update.focus);
        update
    }
}

impl WindowState {
    /// Ends the hold on the first frame, shows the window on X11 when it
    /// waited for that, and asks for the first frame.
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
    fn end_first_frame_hold(&mut self) {
        self.first_frame_hold = None;
        if let Some(maximize) = self.show_after_hold.take() {
            show_x11(&self.window, maximize);
        }
        self.window.request_redraw();
    }

    /// Hands `input` to the app, or to the devtools overlay when the
    /// devtools route it there, and shows or hides the overlay when the
    /// input was its key.
    fn dispatch(&mut self, input: InputEvent) {
        #[cfg(feature = "_devtools")]
        if self.devtools.dispatch(&mut self.app, input) {
            self.presenter.set_overlay(self.devtools.is_open());
            self.toggled = true;
            self.window.request_redraw();
        }
        #[cfg(not(feature = "_devtools"))]
        self.app.handle_event(input);
    }

    /// Returns whether the app, or the devtools overlay while it shows,
    /// has work that needs a frame.
    fn needs_frame(&self) -> bool {
        #[cfg(feature = "_devtools")]
        if self.devtools.needs_frame(&self.app) {
            return true;
        }
        self.app.needs_frame()
    }

    /// Returns the soonest deadline of the app's timers, or of the devtools
    /// overlay's while it shows.
    fn next_deadline(&self) -> Option<Instant> {
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            return match (self.app.next_deadline(), self.devtools.app.next_deadline()) {
                (Some(app), Some(overlay)) => Some(app.min(overlay)),
                (app, overlay) => app.or(overlay),
            };
        }
        self.app.next_deadline()
    }

    /// Runs the timers of the app, and of the devtools overlay while it
    /// shows, that are due.
    fn run_due_timers(&mut self) {
        self.app.run_due_timers();
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            self.devtools.app.run_due_timers();
        }
    }

    fn driven(&self) -> bool {
        self.app.has_tick()
            || self.on_event.is_some()
            || self.script.is_some()
            || self.is_animating()
    }

    /// Returns whether a spring of the app, or of the devtools overlay
    /// while it shows, is moving, or the devtools' paint flashes are still
    /// fading, so the window keeps drawing frames.
    fn is_animating(&self) -> bool {
        #[cfg(feature = "_devtools")]
        if self.devtools.is_fading() || self.devtools.is_open() && self.devtools.app.is_animating()
        {
            return true;
        }
        self.app.is_animating()
    }

    fn apply_window_title(&mut self) {
        if let Some(title) = self.app.take_window_title() {
            self.window.set_title(&title);
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            {
                self.a11y.set_title(title);
                self.delivery.full = true;
            }
        }
    }

    /// Ends the press the window system took over from the app.
    fn release_press(&mut self) {
        #[cfg(feature = "_devtools")]
        self.devtools.release_app_press(&mut self.app);
        #[cfg(not(feature = "_devtools"))]
        self.app.release_press();
    }

    /// Applies the window commands the app queued since the last event.
    ///
    /// The caller runs this during the event whose handler queued the
    /// commands, because the window system honors an interactive move or
    /// resize only while the press that started it is being reported. A
    /// refused move or resize leaves the window where it is, which is the
    /// behavior of a compositor that offers no interactive move, so the
    /// errors carry nothing the app could act on. A call that succeeds hands
    /// the press to the window system, whose release then never reaches the
    /// app, so the app's press ends here. Some window systems report success
    /// and refuse the gesture later; the release that then arrives reaches
    /// no handler, because the app ignores the release of a press it ended.
    /// On the web a close does nothing, like the other commands there.
    fn apply_window_commands(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(icon) = self.app.take_window_icon() {
            self.window
                .set_window_icon(icon.as_ref().and_then(window_icon));
        }
        for command in self.app.take_window_commands() {
            match command {
                WindowCommand::Move => {
                    if self.window.drag_window().is_ok() {
                        self.release_press();
                    }
                }
                WindowCommand::Resize(edge) => {
                    if self
                        .window
                        .drag_resize_window(resize_direction(edge))
                        .is_ok()
                    {
                        self.release_press();
                    }
                }
                WindowCommand::ToggleMaximize => {
                    let maximized = !self.window.is_maximized();
                    self.window.set_maximized(maximized);
                    self.geometry.maximized = self.window.is_maximized();
                    self.app.set_window_state(self.geometry);
                }
                WindowCommand::Close => {
                    // Ending the loop on the web would tear down the page's
                    // input handling, and a page cannot close itself.
                    if cfg!(not(target_arch = "wasm32")) {
                        event_loop.exit();
                    }
                }
                // A command added after this layer is not applied.
                _ => {}
            }
        }
        self.apply_window_title();
    }

    /// Shows the cursor the app asks for, and locks or frees the pointer as
    /// the app asks, when either changed.
    ///
    /// The caller runs this after every event and every frame, because both
    /// can move the hover, change a bound cursor or end a lock without a
    /// pixel changing. A locked pointer stays where it was, or inside the
    /// window where the window system cannot hold it still, and hides.
    fn update_cursor(&mut self) {
        #[cfg(feature = "_devtools")]
        let cursor = self.devtools.cursor(&self.app);
        #[cfg(not(feature = "_devtools"))]
        let cursor = self.app.cursor();
        let requested = self.app.pointer_locked();
        if requested != self.pointer_locked {
            let result = if requested {
                self.window
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined))
            } else {
                self.window.set_cursor_grab(CursorGrabMode::None)
            };
            if result.is_ok() {
                self.pointer_locked = requested;
            }
        }
        let visible = !self.pointer_locked && cursor != Cursor::Hidden;
        if visible != self.cursor_visible {
            self.cursor_visible = visible;
            self.window.set_cursor_visible(visible);
        }
        let icon = cursor_icon(cursor);
        if icon != self.cursor {
            self.cursor = icon;
            self.window.set_cursor(icon);
        }
    }

    /// Reports the area the focused widget offers the input method to the
    /// window system.
    ///
    /// This runs after every window event and after every presented frame,
    /// because the area can move without a pixel changing anywhere: the
    /// window asks for a frame only when the tree has work that changes
    /// pixels, so a caret move inside composed text would otherwise leave
    /// the input method's candidate window where it was. A widget that
    /// reports no area turns the input method off, which is what a window
    /// does while no text field holds the focus.
    ///
    /// After a remount the input method is turned off and held off until
    /// the redraw it requests, which `after_frame` marks, rather than until
    /// the next window event: the window system announces the switch with
    /// an event of its own, and the composition events still on their way
    /// arrive after it. Composition events that arrive while it is held or
    /// off are dropped. On Wayland the redraw waits for the compositor, which
    /// has handled the switch by then, so nothing of the composition reaches
    /// the replaced text field's successor. On X11 the switch takes effect
    /// with the next event from the X server, which can come after that
    /// redraw, so a late composition event can still reach it. macOS keeps
    /// the composition, so there a following keystroke can bring it back.
    fn update_ime(&mut self, after_frame: bool) {
        if self.app.take_ime_reset() {
            if self.ime_allowed {
                self.ime_allowed = false;
                self.translator.forget_composition();
                self.window.set_ime_allowed(false);
            }
            self.ime_area = None;
            self.ime_held = true;
            self.window.request_redraw();
            return;
        }
        if self.ime_held {
            if !after_frame {
                return;
            }
            self.ime_held = false;
        }
        #[cfg(feature = "_devtools")]
        let (area, purpose) = self.devtools.ime_state(&self.app);
        #[cfg(not(feature = "_devtools"))]
        let (area, purpose) = (self.app.ime_area(), self.app.ime_purpose());
        if purpose != self.ime_purpose {
            self.ime_purpose = purpose;
            self.window.set_ime_purpose(match purpose {
                smudge_core::input::ImePurpose::Password => winit::window::ImePurpose::Password,
                _ => winit::window::ImePurpose::Normal,
            });
        }
        // Where the input method cannot be told the text is a password, a
        // password field takes plain keys, as native password fields do,
        // so no composition window ever sees what is typed.
        let area = area.filter(|_| {
            !(self.ime_off_for_passwords && purpose == smudge_core::input::ImePurpose::Password)
        });
        if area == self.ime_area && self.scale == self.ime_scale {
            return;
        }
        self.ime_area = area;
        self.ime_scale = self.scale;
        match area {
            Some(area) => {
                if !self.ime_allowed {
                    self.ime_allowed = true;
                    self.window.set_ime_allowed(true);
                }
                self.window.set_ime_cursor_area(
                    LogicalPosition::new(f64::from(area.x0), f64::from(area.y0)),
                    LogicalSize::new(f64::from(area.width()), f64::from(area.height())),
                );
            }
            None => {
                if self.ime_allowed {
                    self.ime_allowed = false;
                    self.translator.forget_composition();
                    self.window.set_ime_allowed(false);
                }
            }
        }
    }

    /// Sends the accessibility projection to the adapter when the backend is
    /// reading the tree and something changed.
    ///
    /// This runs after a frame or before the event loop sleeps. A request
    /// for the tree, a new title, a scale change or too many changes for an
    /// incremental update sends the whole tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    fn update_a11y(&mut self, app_woke: bool, before_wait: bool) {
        match self.delivery.work(
            &self.app,
            app_woke,
            before_wait,
            !before_wait && app_woke && self.driven(),
        ) {
            A11yWork::Idle => {}
            A11yWork::Redraw => {
                if self.rendered && !self.driven() {
                    self.window.request_redraw();
                }
            }
            A11yWork::Publish => {
                if let Some(update) = self.delivery.update(
                    &mut self.a11y,
                    &mut self.app,
                    self.physical,
                    self.scale,
                    app_woke,
                ) {
                    self.adapter.update_if_active(|| {
                        self.delivery.accept(
                            &self.reader_generation,
                            update,
                            &mut self.a11y,
                            &mut self.app,
                            (self.physical, self.scale),
                            app_woke,
                        )
                    });
                }
            }
        }
    }

    /// Returns whether the script or the window's present limit is complete.
    fn finished(&self) -> bool {
        self.script.as_ref().is_some_and(|script| script.finished) || self.pacing.reached_limit()
    }
}

/// Builds the presentation path the window opens with.
///
/// The GPU path asks the window system for an adapter when the choice can use
/// one. An automatic choice falls back on the CPU renderer whenever that
/// fails or finds only a software rasterizer; an explicit GPU request fails
/// the run instead.
fn create_presenter(
    window: &Arc<Window>,
    choice: RendererChoice,
    width: u32,
    height: u32,
    show_damage: bool,
) -> Result<Presenter, PlatformError> {
    #[cfg(not(feature = "gpu"))]
    {
        match choice {
            RendererChoice::Gpu => Err(PlatformError::Renderer(String::from(
                "the GPU renderer needs a build with the gpu feature",
            ))),
            _ => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
                window,
                width,
                height,
                show_damage,
            )?))),
        }
    }
    #[cfg(feature = "gpu")]
    match choice {
        RendererChoice::Cpu => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
            window,
            width,
            height,
            show_damage,
        )?))),
        // The overlay tints the window buffer of the CPU path, so an
        // automatic choice keeps the CPU renderer while it is on.
        RendererChoice::Auto if show_damage => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
            window,
            width,
            height,
            show_damage,
        )?))),
        RendererChoice::Gpu | RendererChoice::Auto => {
            let explicit = choice == RendererChoice::Gpu;
            if explicit && show_damage {
                return Err(PlatformError::Renderer(String::from(
                    "the damage overlay tints the window buffer of the CPU \
                     presentation path and cannot run on the GPU renderer",
                )));
            }
            match crate::gpu::GpuPath::new(window, width, height, explicit)? {
                Some(gpu) => Ok(Presenter::Gpu(Box::new(gpu))),
                None => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
                    window,
                    width,
                    height,
                    show_damage,
                )?))),
            }
        }
    }
}

#[derive(Clone, Copy)]
struct PresentedFrame {
    stats: PresentStats,
    coverage: RasterDraw,
}

#[cfg(any(feature = "gpu", test))]
impl PresentedFrame {
    fn full_surface_pixels(self) -> u64 {
        u64::from(self.stats.surface_width) * u64::from(self.stats.surface_height)
    }
}

fn observe_frame_attempt(
    script: Option<(u64, &mut FrameScript)>,
    stats: &FrameStats,
    presented: Option<PresentedFrame>,
    publish: impl FnOnce(PresentedFrame),
) {
    if let Some((step, script)) = script {
        script.complete(step, stats, presented.map(|frame| frame.stats));
    }
    if let Some(frame) = presented {
        publish(frame);
    }
}

/// The renderer and presentation path a window presents with.
///
/// Both paths are boxed: the wgpu handles of the GPU path and the renderer
/// state of the CPU path dwarf a boxed pointer, and the enum only dispatches.
enum Presenter {
    /// The CPU renderer, presenting through the software surface.
    Cpu(Box<CpuPresenter>),
    /// The GPU renderer, presenting through a wgpu surface.
    #[cfg(feature = "gpu")]
    Gpu(Box<crate::gpu::GpuPath>),
}

impl Presenter {
    /// Renders the frame and presents it, returning the statistics of a
    /// presented frame.
    ///
    /// A frame that changed nothing while the app draws frames on its own is
    /// skipped, and so is any frame of a surface without pixels. Only the GPU
    /// renderer misses a frame, when its surface has no texture to give.
    ///
    /// `over` is a frame drawn over `frame`, the devtools overlay's, which
    /// never reaches what the renderer keeps of `frame`. The CPU renderer
    /// draws it apart, and the time that takes comes back beside the
    /// statistics, which leave it out. The GPU renderer draws both in one
    /// render, so there the raster time includes it and the time beside the
    /// statistics is zero.
    fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        driven: bool,
    ) -> Result<Attempt<(PresentedFrame, Duration)>, PlatformError> {
        match self {
            Presenter::Cpu(cpu) => Ok(cpu
                .render_and_present(frame, over, driven)?
                .map_or(Attempt::Skipped, Attempt::Presented)),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(gpu) => Ok(match gpu.render_and_present(frame, over, driven)? {
                Attempt::Presented((stats, overlay)) => Attempt::Presented((
                    PresentedFrame {
                        stats,
                        coverage: RasterDraw::Full,
                    },
                    overlay,
                )),
                Attempt::Skipped => Attempt::Skipped,
                Attempt::Missed => Attempt::Missed,
                Attempt::Covered => Attempt::Covered,
            }),
        }
    }

    fn raster_pixels(&mut self, presented: PresentedFrame) -> Option<u64> {
        match self {
            Presenter::Cpu(cpu) => cpu.frames.raster_pixels(presented.coverage),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(_) => Some(presented.full_surface_pixels()),
        }
    }

    /// Prepares for a frame drawn over every frame from now on, or for none.
    #[cfg(feature = "_devtools")]
    fn set_overlay(&mut self, shown: bool) {
        match self {
            Presenter::Cpu(cpu) => cpu.frames.set_overlay(shown),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(_) => {}
        }
    }

    /// Takes the window's new extent.
    fn resize(&mut self, width: NonZeroU32, height: NonZeroU32) -> Result<(), PlatformError> {
        match self {
            Presenter::Cpu(cpu) => cpu.resize(width, height),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(gpu) => gpu.resize(width.get(), height.get()),
        }
    }

    /// Returns the GPU adapter this presenter draws on, when it has one.
    #[cfg(feature = "gpu")]
    fn adapter_summary(&self) -> Option<AdapterSummary> {
        match self {
            Presenter::Cpu(_) => None,
            Presenter::Gpu(gpu) => Some(gpu.adapter_summary()),
        }
    }
}

/// The CPU renderer and the software surface it presents through.
struct CpuPresenter {
    /// The surface that holds the pixels the window shows.
    surface: Surface<SharedWindow, SharedWindow>,
    /// The window whose frames are presented, notified before every present.
    window: SharedWindow,
    /// The renderer and what it knows about the window buffers.
    frames: CpuFrames,
    /// The surface width in physical pixels.
    width: u32,
    /// The surface height in physical pixels.
    height: u32,
    /// Scratch for the damage rectangles the next present reports.
    reported: Vec<softbuffer::Rect>,
}

impl CpuPresenter {
    /// Creates the surface and the renderer for a window of `width` by
    /// `height` physical pixels.
    ///
    /// A window without pixels gets a renderer without pixels, and nothing
    /// presents until a resize gives the window an extent.
    fn new(
        window: &Arc<Window>,
        width: u32,
        height: u32,
        show_damage: bool,
    ) -> Result<CpuPresenter, PlatformError> {
        let shared = SharedWindow(Arc::clone(window));
        let context = Context::new(shared.clone()).map_err(PlatformError::Surface)?;
        let mut surface = Surface::new(&context, shared).map_err(PlatformError::Surface)?;
        drop(context);
        if let (Some(width), Some(height)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            surface
                .resize(width, height)
                .map_err(PlatformError::Surface)?;
        }
        Ok(CpuPresenter {
            surface,
            window: SharedWindow(Arc::clone(window)),
            frames: CpuFrames::new(width, height, show_damage),
            width,
            height,
            reported: Vec::new(),
        })
    }

    /// Takes the window's new extent.
    fn resize(&mut self, width: NonZeroU32, height: NonZeroU32) -> Result<(), PlatformError> {
        self.surface
            .resize(width, height)
            .map_err(PlatformError::Surface)?;
        self.width = width.get();
        self.height = height.get();
        self.frames.resize(self.width, self.height);
        Ok(())
    }

    /// Renders the frame and presents it.
    ///
    /// [`CpuFrames::draw`] decides what the acquired buffer is missing and
    /// draws it, and the present reports that region as damage when it is
    /// known.
    ///
    /// Before every present, the window is told that a frame is about to
    /// show. That is the order winit needs on Wayland: it schedules a frame
    /// callback that paces the next redraw, and presenting without it lets
    /// frames outrun the compositor until a present waits forever for the
    /// buffer it cannot get.
    ///
    /// Returns the statistics of a presented frame, or `Ok(None)` when nothing
    /// was presented: a surface without pixels, or a frame with no damage
    /// while the app draws frames on its own, through a tick, an event hook
    /// or a moving spring. Such a frame changed nothing, so the window still
    /// shows the last present, no buffer is taken, and the frame limit does
    /// not count it. An empty frame otherwise is a redraw the window
    /// system asked for, such as an X11 window being shown again, and presents
    /// the whole surface to restore the window's contents.
    fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        driven: bool,
    ) -> Result<Option<(PresentedFrame, Duration)>, PlatformError> {
        let (width, height) = (self.width, self.height);
        if width == 0 || height == 0 || self.frames.skips(frame, over, driven) {
            return Ok(None);
        }
        let acquire_start = Instant::now();
        let mut buffer = self.surface.buffer_mut().map_err(PlatformError::Surface)?;
        let acquire = acquire_start.elapsed();
        let age = buffer.age();
        let drawn = self.frames.draw(frame, over, age, &mut buffer);
        let present_start = Instant::now();
        self.window.0.pre_present_notify();
        if drawn.with_damage {
            self.reported.clear();
            self.reported
                .extend(self.frames.region().iter().filter_map(|rect| {
                    Some(softbuffer::Rect {
                        x: rect.x,
                        y: rect.y,
                        width: NonZeroU32::new(rect.width)?,
                        height: NonZeroU32::new(rect.height)?,
                    })
                }));
            buffer
                .present_with_damage(&self.reported)
                .map_err(PlatformError::Surface)?;
        } else {
            buffer.present().map_err(PlatformError::Surface)?;
        }
        self.frames.presented(frame);
        let stats = PresentStats {
            buffer_age: age,
            with_damage: drawn.with_damage,
            bytes_copied: drawn.bytes_copied,
            surface_width: width,
            surface_height: height,
            raster: drawn.raster,
            acquire,
            present: drawn.copy + present_start.elapsed(),
            renderer: "cpu",
        };
        Ok(Some((
            PresentedFrame {
                stats,
                coverage: drawn.coverage,
            },
            drawn.overlay,
        )))
    }
}

/// Installs the whole report before the first frame is released or a new one requested.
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
fn apply_appearance(app: &mut App, report: crate::color_scheme::Appearance) {
    app.set_system_color_scheme(report.scheme);
    app.set_system_accent(report.accent);
    app.set_system_contrast(report.contrast);
}

/// Starts reporting the system's reduced-motion setting to `app`, now and
/// whenever it changes.
///
/// On Linux and the other free desktops the settings portal holds it, and
/// on the web the `prefers-reduced-motion` media query, which report
/// through `proxy`. Windows and macOS answer it on demand, so the app gets
/// it here, and again whenever the window regains the focus. Elsewhere
/// nothing reports it, and the app keeps what it set itself.
fn watch_reduced_motion(app: &mut App, proxy: &winit::event_loop::EventLoopProxy<UserEvent>) {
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
    {
        let proxy = proxy.clone();
        crate::color_scheme::start_reduced_motion(move |reduced| {
            let _ = proxy.send_event(PlatformEvent::ReducedMotionChanged(reduced));
        });
    }
    #[cfg(target_arch = "wasm32")]
    watch_motion_query(proxy.clone());
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    if let Some(reduced) = crate::reduced_motion::reduced() {
        app.set_system_reduced_motion(reduced);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = &app;
    #[cfg(not(any(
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
    )))]
    let _ = proxy;
}

/// Reports the page's `prefers-reduced-motion` media query through `proxy`,
/// now and on every change.
#[cfg(target_arch = "wasm32")]
fn watch_motion_query(proxy: winit::event_loop::EventLoopProxy<UserEvent>) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(Some(query)) = window.match_media("(prefers-reduced-motion: reduce)") else {
        return;
    };
    let _ = proxy.send_event(PlatformEvent::ReducedMotionChanged(query.matches()));
    let listener = Closure::<dyn Fn(web_sys::MediaQueryListEvent)>::new(
        move |event: web_sys::MediaQueryListEvent| {
            let _ = proxy.send_event(PlatformEvent::ReducedMotionChanged(event.matches()));
        },
    );
    let _ = query.add_event_listener_with_callback("change", listener.as_ref().unchecked_ref());
    // The listener lives as long as the page, which the window does too.
    listener.forget();
}

/// The app's color scheme for the theme the window system reports.
#[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
fn color_scheme(theme: winit::window::Theme) -> smudge_core::theme::ColorScheme {
    match theme {
        winit::window::Theme::Light => smudge_core::theme::ColorScheme::Light,
        winit::window::Theme::Dark => smudge_core::theme::ColorScheme::Dark,
    }
}

/// Keeps the last usable restore size through maximization and minimization.
fn observe_size(
    mut geometry: Geometry,
    physical: PhysicalSize<u32>,
    scale: f32,
    maximized: bool,
) -> Geometry {
    geometry.maximized = maximized;
    if !maximized && scale.is_finite() && scale > 0.0 && physical.width > 0 && physical.height > 0 {
        geometry.size = logical_size(physical, scale);
    }
    geometry
}

/// Converts a physical desktop position to logical pixels. Canvas positions
/// are relative to the browser viewport and do not enter desktop geometry.
fn desktop_position(physical: PhysicalPosition<i32>, scale: f32) -> Option<Point> {
    if cfg!(target_arch = "wasm32") || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let logical = physical.to_logical::<f32>(f64::from(scale));
    Some(Point {
        x: logical.x,
        y: logical.y,
    })
}

/// Reads the outer position when the window system exposes it. Wayland does
/// not report desktop positions, and the web exposes only a canvas position.
fn window_position(window: &Window, scale: f32) -> Option<Point> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    desktop_position(window.outer_position().ok()?, scale)
}

/// Uses the destination monitor's scale, not the scale the window starts on.
fn restore_position(
    point: Point,
    monitors: impl IntoIterator<Item = (PhysicalPosition<i32>, PhysicalSize<u32>, f64)>,
) -> Option<PhysicalPosition<i32>> {
    let mut found = None;
    for (origin, size, scale) in monitors {
        let x = (f64::from(point.x) * scale).round();
        let y = (f64::from(point.y) * scale).round();
        let left = f64::from(origin.x);
        let top = f64::from(origin.y);
        if scale.is_finite()
            && scale > 0.0
            && x >= left
            && x < left + f64::from(size.width)
            && y >= top
            && y < top + f64::from(size.height)
            && x <= f64::from(i32::MAX)
            && y <= f64::from(i32::MAX)
        {
            let position = PhysicalPosition::new(x as i32, y as i32);
            if found.is_some_and(|other| other != position) {
                return None;
            }
            found = Some(position);
        }
    }
    found
}

/// Converts a physical size to logical pixels for `scale`.
fn logical_size(physical: PhysicalSize<u32>, scale: f32) -> Size {
    Size {
        width: physical.width as f32 / scale,
        height: physical.height as f32 / scale,
    }
}

/// Converts an image into a window icon, whose pixels the window system
/// takes as straight RGBA, or `None` when it refuses the size.
fn window_icon(image: &smudge_core::image::Image) -> Option<winit::window::Icon> {
    let rgba = straight_rgba(image.pixels());
    winit::window::Icon::from_rgba(rgba, image.width(), image.height()).ok()
}

/// Converts premultiplied RGBA8 pixels to straight ones.
fn straight_rgba(premultiplied: &[u8]) -> Vec<u8> {
    let mut rgba = premultiplied.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha == 0 {
            continue;
        }
        for channel in &mut pixel[..3] {
            let straight = (u16::from(*channel) * 255 + alpha / 2) / alpha;
            *channel = u8::try_from(straight.min(255)).unwrap_or(u8::MAX);
        }
    }
    rgba
}

/// Maps the app's cursor onto the window system's icon.
///
/// The resize directions map onto the icons the window system shows while it
/// resizes that edge or corner itself, so a handle shows the same look both
/// ways.
fn cursor_icon(cursor: Cursor) -> CursorIcon {
    match cursor {
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::Resize(edge) => CursorIcon::from(resize_direction(edge)),
        Cursor::ColumnResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        // A cursor added after this layer shows the default.
        _ => CursorIcon::Default,
    }
}

/// Maps the app's resize edge onto the window system's resize direction.
fn resize_direction(edge: smudge_core::window::ResizeEdge) -> ResizeDirection {
    use smudge_core::window::ResizeEdge;
    match edge {
        ResizeEdge::North => ResizeDirection::North,
        ResizeEdge::South => ResizeDirection::South,
        ResizeEdge::East => ResizeDirection::East,
        ResizeEdge::West => ResizeDirection::West,
        ResizeEdge::NorthEast => ResizeDirection::NorthEast,
        ResizeEdge::NorthWest => ResizeDirection::NorthWest,
        ResizeEdge::SouthEast => ResizeDirection::SouthEast,
        ResizeEdge::SouthWest => ResizeDirection::SouthWest,
    }
}

/// Sets the application name the window system reports for the window.
///
/// Both windowing protocols carry the name through an extension trait whose
/// method is called `with_name`, so each call sits in a block where only one
/// trait is in scope. On Wayland the first name is the `xdg_toplevel` app id
/// and the second is ignored; on X11 they are the class and the instance of
/// the WM_CLASS.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn with_app_name(attributes: WindowAttributes, app_id: String) -> WindowAttributes {
    let attributes = {
        use winit::platform::wayland::WindowAttributesExtWayland as _;
        attributes.with_name(app_id.clone(), app_id.clone())
    };
    {
        use winit::platform::x11::WindowAttributesExtX11 as _;
        attributes.with_name(app_id.clone(), app_id)
    }
}

/// Returns whether a password field turns the input method off: always on
/// Windows, which ignores the purpose of the text and still combines dead
/// keys without the input method.
#[cfg(target_os = "windows")]
fn ime_off_for_passwords(_event_loop: &ActiveEventLoop) -> bool {
    true
}

/// Returns whether a password field turns the input method off: under X11,
/// which ignores the purpose of the text and still combines dead keys
/// without the input method, and not under Wayland, which takes the purpose.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn ime_off_for_passwords(event_loop: &ActiveEventLoop) -> bool {
    use winit::platform::x11::ActiveEventLoopExtX11 as _;
    event_loop.is_x11()
}

/// Returns whether a password field turns the input method off: never on
/// the other platforms, such as macOS, which combines dead keys only
/// through the input method, or the web, which has none.
#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
)))]
fn ime_off_for_passwords(_event_loop: &ActiveEventLoop) -> bool {
    false
}

/// Returns how far apart to start the frames of an app that keeps itself
/// awake in `window`, or `None` when the window system paces redraws itself.
///
/// The period is the refresh period of the window's monitor, or of a 60 Hz
/// display when the monitor does not report its rate.
fn frame_period(window: &Window) -> Option<Duration> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    {
        use winit::platform::wayland::WindowExtWayland;
        if window.xdg_toplevel().is_some() {
            return None;
        }
    }
    Some(
        window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .filter(|millihertz| *millihertz > 0)
            .map_or(DEFAULT_PERIOD, |millihertz| {
                Duration::from_secs_f64(1_000.0 / f64::from(millihertz))
            }),
    )
}

/// Returns when the next frame should start, given that the last one
/// started at `started` and frames start `period` apart, or `None` when it
/// is due already.
///
/// A frame that ran late starts the next one at once, and only one: the
/// schedule does not try to catch up with frames it missed.
fn next_frame_at(started: Instant, period: Duration, now: Instant) -> Option<Instant> {
    let at = started + period;
    (at > now).then_some(at)
}

/// Shows the window on X11 and maximizes it right after when `maximize` is
/// set, since X11 maximizes only a mapped window.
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
fn show_x11(window: &Window, maximize: bool) {
    window.set_visible(true);
    if maximize {
        window.set_maximized(true);
    }
}

/// What the window does about the next timer while its first frame may be
/// held.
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
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum HoldDecision {
    /// Nothing holds the first frame.
    Free,
    /// The first frame is held, and the window sleeps until this instant.
    Until(Instant),
    /// The hold is over and ends now.
    Over,
}

/// Decides what the window does about the next timer when its first frame
/// is held until `hold`. The timer plays no part: nothing of the app runs
/// until the hold ends.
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
fn hold_decision(hold: Option<Instant>, now: Instant) -> HoldDecision {
    match hold {
        Some(until) if until > now => HoldDecision::Until(until),
        Some(_) => HoldDecision::Over,
        None => HoldDecision::Free,
    }
}

/// What the window does about the next timer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum WaitDecision {
    /// A timer is already due: run the frame that fires it now.
    Now,
    /// Sleep until the soonest timer fires.
    Until(Instant),
    /// No timer is scheduled: wait for events.
    Wait,
}

/// Decides what the window does about the next timer due at `deadline`.
fn wait_decision(deadline: Option<Instant>, now: Instant) -> WaitDecision {
    match deadline {
        Some(deadline) if deadline <= now => WaitDecision::Now,
        Some(deadline) => WaitDecision::Until(deadline),
        None => WaitDecision::Wait,
    }
}

/// The control flow a window that draws its own frames sleeps in until the
/// next one, given when that frame is due.
///
/// A frame that is due, or none at all, waits for events: the redraw the
/// window asked for wakes the loop when the display takes the frame. A
/// deadline left over from an earlier frame would already have passed, and
/// the loop would wake at once again and again until then.
fn frame_flow(decision: WaitDecision) -> ControlFlow {
    match decision {
        WaitDecision::Until(at) => ControlFlow::WaitUntil(at),
        WaitDecision::Now | WaitDecision::Wait => ControlFlow::Wait,
    }
}

/// A window handle that the presentation surfaces can own.
///
/// The surfaces store the window they present to and the platform state keeps
/// the window too, so both hold the same allocation. The `Arc` makes the
/// handle sendable, which the wgpu surface target requires.
#[derive(Clone)]
pub(crate) struct SharedWindow(pub(crate) Arc<Window>);

impl HasWindowHandle for SharedWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.window_handle()
    }
}

impl HasDisplayHandle for SharedWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.display_handle()
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;

/// The record the devtools keep of one frame: the app's `frame` statistics,
/// and `presented`, the statistics of its present, or `None` when it was
/// skipped. The raster time is taken as the renderer reports it, so on the GPU
/// it includes any overlay drawn.
#[cfg(feature = "_devtools")]
fn frame_record(
    frame: &smudge_core::app::FrameStats,
    presented: Option<PresentStats>,
) -> smudge_devtools::FrameRecord {
    let present = presented.unwrap_or_default();
    smudge_devtools::FrameRecord {
        flush: frame.flush,
        layout: frame.layout,
        paint: frame.paint,
        list: frame.list,
        damage: frame.damage,
        raster: present.raster,
        acquire: present.acquire,
        present: present.present,
        presented: presented.is_some(),
        nodes_painted: frame.nodes_painted,
        damage_rects: frame.damage_rects,
        damage_pixels: frame.damage_pixels,
        damage_pixels_before_merge: frame.damage_pixels_before_merge,
        flush_rounds: frame.flush_rounds,
        layout_ran: frame.layout_ran,
    }
}
