//! The window, its run loop and the frames it presents.

#[cfg(all(feature = "_window", not(target_os = "android")))]
use std::ops::ControlFlow as ScriptFlow;
use std::rc::Rc;

use smudge_core::app::{App, FrameStats, RepaintMode};
use smudge_core::element::AnyElement;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use smudge_core::element::IntoElement;
use smudge_core::geometry::Size;
use smudge_core::window::WindowAttributes;
#[cfg(all(feature = "wayland", target_os = "linux"))]
use smudge_core::window::{SurfaceRole, layer_made};

#[cfg(all(feature = "_window", not(target_os = "android")))]
use crate::backend::winit;
#[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
use crate::backend::{PlatformEvent, Waker};
#[cfg(all(
    feature = "_window",
    not(any(target_family = "wasm", target_os = "android"))
))]
use crate::desktop_theme::Locations;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use crate::driver::{FrameScript, Setup};
#[cfg(all(feature = "_window", target_os = "linux"))]
use crate::error::BackendError;
#[cfg(all(feature = "_window", not(target_os = "android")))]
use crate::error::PlatformError;
use crate::present::{PresentStats, PresentStatsHandle};
use crate::renderer::RendererChoice;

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

/// What a backend that has to draw a window's decorations itself wraps the
/// root of that window in.
///
/// It gets the root and returns the element that shows it with a title bar
/// and borders around it.
pub type ClientFrame = Rc<dyn Fn(AnyElement) -> AnyElement>;

/// When a run ends because windows close.
///
/// Whichever it is, [`window::quit`](smudge_core::window::quit) ends the run at
/// once. On the web the page owns the one canvas, so nothing the app does ends
/// the run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunUntil {
    /// The run ends with the window it started with, and every other window
    /// closes with it.
    #[default]
    FirstWindowCloses,
    /// The run ends when no window is left. The first window can close before
    /// the others, and what its root holds lives on until the run ends.
    ///
    /// A window that is not
    /// [`visible`](smudge_core::window::WindowAttributes::visible) does not
    /// count, and the run does not end before one that is has opened. One that
    /// [`set_visible`](smudge_core::window::set_visible) hides still counts as
    /// open.
    LastWindowCloses,
    /// The run goes on without a window, and only the app ends it.
    Quit,
}

/// The settings an app runs with, and the attributes of its first window.
///
/// [`WindowAttributes`] convert into the options of a run that sets nothing
/// else, so the functions that open a window take either of the two.
///
/// ```
/// use smudge_core::geometry::Size;
/// use smudge_core::window::WindowAttributes;
/// use smudge_platform::{RendererChoice, WindowOptions};
///
/// let options = WindowOptions {
///     window: WindowAttributes::new()
///         .title("Counter")
///         .size(Size::new(280.0, 140.0)),
///     renderer: RendererChoice::Auto,
///     ..WindowOptions::default()
/// };
/// assert_eq!(options.window.title, "Counter");
/// ```
#[derive(Clone)]
pub struct WindowOptions {
    /// What the first window opens with.
    ///
    /// A translucent literal as the clear color of an ordinary window is
    /// rejected before the window opens. A surface of a desktop shell takes one
    /// and shows what is behind it. Tokens resolve in the root of the window; a
    /// translucent token is reported and drawn opaque.
    pub window: WindowAttributes,
    /// The languages that the app has texts in, as BCP 47 tags, with the one to
    /// fall back to first.
    ///
    /// The app shows the first of the person's languages that is among them.
    /// [`window::language`](smudge_core::window::language) returns it from the
    /// first build on, and the app is mirrored when it is written from right to
    /// left. [`App::set_languages`] has the details, and replaces them while
    /// the app runs. Without any, the app is laid out from left to right.
    pub languages: Vec<String>,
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
    /// When closing a window ends the run.
    pub run_until: RunUntil,
    /// The frame around the root of a window whose decorations the window
    /// system leaves to the app.
    ///
    /// An app whose first window is a layer surface draws it around its ordinary
    /// windows where the compositor draws no frame for them, as long as
    /// [`WindowAttributes::decorations`] is on. A compositor can change its mind
    /// while the window is open. The frame comes or goes then, and the content
    /// stays mounted and keeps its state.
    ///
    /// The frame takes its room from the size of the window, also when it comes
    /// later. A window of 800 by 600 stays that large, and its content fills what
    /// the frame leaves.
    ///
    /// With `None` such a window has no frame. The functions of the `smudge` crate
    /// that run an app put its `window_frame` here if the app sets nothing.
    /// Everywhere else the window system draws the frame, and this has no effect.
    pub client_frame: Option<ClientFrame>,
    /// The id of a `<canvas>` element on the page that the window draws
    /// into, on the web.
    ///
    /// `None`, the default, appends a new canvas to the page's body. With an
    /// id, the window takes the page's own canvas, keeps the size and style
    /// the page gives it instead of applying
    /// [`WindowAttributes::size`], and
    /// follows that size as it changes. An id that names no element, or an
    /// element that is not a canvas, makes the run return
    /// [`PlatformError::WebCanvas`](crate::PlatformError::WebCanvas) before the
    /// event loop starts. Off the web the field is ignored.
    pub web_canvas: Option<String>,
}

impl WindowOptions {
    /// Sets the title and the requested size in logical pixels of the first
    /// window. All other options keep their defaults.
    ///
    /// ```
    /// use smudge_core::geometry::Size;
    /// use smudge_platform::WindowOptions;
    ///
    /// let options = WindowOptions::new("Counter", Size::new(280.0, 140.0));
    /// assert_eq!(options.window.title, "Counter");
    /// assert_eq!(options.window.size, Size::new(280.0, 140.0));
    /// ```
    pub fn new(title: impl Into<String>, size: Size) -> Self {
        WindowAttributes::new().title(title).size(size).into()
    }

    /// Sets [`languages`](Self::languages), the ones that the app has texts in.
    ///
    /// ```
    /// use smudge_core::geometry::Size;
    /// use smudge_platform::WindowOptions;
    ///
    /// let options = WindowOptions::new("Notes", Size::new(480.0, 320.0)).languages(["en", "ar"]);
    /// assert_eq!(options.languages, ["en", "ar"]);
    /// ```
    pub fn languages(mut self, languages: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.languages = languages.into_iter().map(Into::into).collect();
        self
    }
}

impl From<WindowAttributes> for WindowOptions {
    fn from(window: WindowAttributes) -> Self {
        WindowOptions {
            window,
            ..Self::default()
        }
    }
}

impl Default for WindowOptions {
    fn default() -> Self {
        WindowOptions {
            window: WindowAttributes::default(),
            languages: Vec::new(),
            repaint: RepaintMode::Damage,
            show_damage: false,
            renderer: RendererChoice::default(),
            stats: None,
            on_frame: None,
            on_event: None,
            frame_limit: None,
            run_until: RunUntil::default(),
            client_frame: None,
            web_canvas: None,
        }
    }
}

impl std::fmt::Debug for WindowOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowOptions")
            .field("window", &self.window)
            .field("languages", &self.languages)
            .field("repaint", &self.repaint)
            .field("show_damage", &self.show_damage)
            .field("renderer", &self.renderer)
            .field("stats", &self.stats)
            .field("on_frame", &self.on_frame.is_some())
            .field("on_event", &self.on_event.is_some())
            .field("frame_limit", &self.frame_limit)
            .field("run_until", &self.run_until)
            .field("client_frame", &self.client_frame.is_some())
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
/// Returns [`PlatformError::ClearColor`] when the clear color of an ordinary
/// window is a translucent literal, [`PlatformError::Renderer`] when the
/// [`WindowOptions::renderer`] choice or its environment override cannot be
/// used, [`PlatformError::Disconnected`] when the connection to the window
/// system breaks, and [`PlatformError::Backend`] when the window system
/// fails otherwise.
///
/// # Examples
///
/// ```no_run
/// use smudge_core::geometry::{Color, Size};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_core::window::WindowAttributes;
/// use smudge_platform::run;
///
/// run(
///     WindowAttributes::new()
///         .title("Smudge")
///         .size(Size::new(320.0, 200.0))
///         .clear_color(Color::WHITE),
///     || panel().width(px(120.0)).height(px(40.0)).background(Color::BLACK),
/// )?;
/// # Ok::<(), smudge_platform::PlatformError>(())
/// ```
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub fn run<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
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
///   [`WindowAttributes::size`] unless the page's style sheet sizes it with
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
/// Returns [`PlatformError::ClearColor`] when the clear color of an ordinary
/// window is a translucent literal, checked before the event loop is created,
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
/// use smudge_core::window::WindowAttributes;
/// use smudge_platform::run_with;
///
/// let (color, set_color) = reactive::signal_local(Color::BLACK);
/// run_with(
///     WindowAttributes::new()
///         .title("Smudge")
///         .size(Size::new(320.0, 200.0))
///         .clear_color(Color::WHITE),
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
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub fn run_with<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    start(setup(options.into(), build, configure)?)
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
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub fn run_with_frame_script<E: IntoElement + 'static>(
    options: impl Into<WindowOptions>,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
    before: impl FnMut(u64, &mut App) + 'static,
    after: impl FnMut(u64, &FrameStats, Option<PresentStats>) -> ScriptFlow<()> + 'static,
) -> Result<(), PlatformError> {
    let mut setup = setup(options.into(), build, configure)?;
    setup.script = Some(FrameScript {
        before: Box::new(before),
        after: Box::new(after),
        next: 0,
        finished: false,
    });
    start(setup)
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
/// use smudge_core::window::WindowAttributes;
/// use smudge_platform::run_view;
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
///     WindowAttributes::new().title("Smudge"),
///     State {
///         width: RwSignal::new(120.0),
///     },
///     view,
/// )?;
/// # Ok::<(), smudge_platform::PlatformError>(())
/// ```
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub fn run_view<S: 'static>(
    options: impl Into<WindowOptions>,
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
/// use smudge_core::window::WindowAttributes;
/// use smudge_platform::run_view_with;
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
///     WindowAttributes::new().title("Smudge"),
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
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub fn run_view_with<S: 'static>(
    options: impl Into<WindowOptions>,
    state: S,
    view: fn(&S) -> AnyElement,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    #[cfg(not(all(feature = "hot-reload", feature = "_window", target_os = "linux")))]
    {
        run_with(options, move || view(&state), configure)
    }
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
    {
        let state = Rc::new(state);
        let first = Rc::clone(&state);
        // Patches are applied only once the window is open, so the first
        // build runs the view as the binary was built.
        let mut setup = setup(options.into(), move || view(&first), configure)?;
        setup.remount = Some(Box::new(move |app| {
            let view = crate::hot::current(view)?;
            Ok(app.remount(|| view(&state)))
        }));
        #[cfg(feature = "headless-cli")]
        let Some(setup) = crate::headless_cli::divert(setup)? else {
            return Ok(());
        };
        let prepared = Prepared::new(setup)?;
        let waker = prepared.waker();
        // The receiver's thread is left to run until the process ends, since
        // it waits on the builder's socket. A patch the closed loop does not
        // take is dropped, which answers it as failed.
        let reporter = waker.clone();
        let _receiver = crate::hot::start(
            move |patch| {
                waker.post(PlatformEvent::HotPatch(patch));
            },
            move |build| {
                reporter.post(PlatformEvent::HotBuild(build));
            },
            view as usize,
            crate::hot::state_probe::<S>(),
        );
        prepared.run()
    }
}

/// Runs `setup` in a window until it ends, or without one where the environment
/// asks for that.
#[cfg(all(feature = "_window", not(target_os = "android")))]
fn start(setup: Setup) -> Result<(), PlatformError> {
    #[cfg(all(feature = "headless-cli", not(target_arch = "wasm32")))]
    let Some(setup) = crate::headless_cli::divert(setup)? else {
        return Ok(());
    };
    Prepared::new(setup)?.run()
}

/// An app and the event loop that its first window asks for.
#[cfg(all(feature = "_window", not(target_os = "android")))]
enum Prepared {
    /// The loop of the windowing library, for ordinary windows.
    Winit(Box<winit::Prepared>),
    /// The loop for the surfaces of a desktop shell, and for ordinary windows
    /// where [`wants_native`] says so.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    Layer(Box<crate::wayland::Prepared>),
    /// The loop for ordinary windows on X11 where [`wants_native`] says so.
    #[cfg(all(feature = "x11", target_os = "linux"))]
    X11(Box<crate::x11::Prepared>, crate::x11::DebugBuild),
}

#[cfg(all(feature = "_window", not(target_os = "android")))]
impl Prepared {
    /// Creates the event loop that runs `setup`.
    fn new(setup: Setup) -> Result<Prepared, PlatformError> {
        #[cfg(target_os = "linux")]
        let native = wants_native()?;
        #[cfg(all(feature = "wayland", target_os = "linux"))]
        if layer_made() && matches!(setup.options.window.role, SurfaceRole::Layer(_)) {
            return crate::wayland::prepare(setup).map(|layer| Prepared::Layer(Box::new(layer)));
        }
        #[cfg(target_os = "linux")]
        if native {
            return Prepared::native(setup);
        }
        winit::prepare(setup).map(|prepared| Prepared::Winit(Box::new(prepared)))
    }

    /// Creates the event loop of this crate that runs `setup`: that of Wayland where
    /// the session has a compositor, and that of X11 elsewhere.
    #[cfg(target_os = "linux")]
    fn native(setup: Setup) -> Result<Prepared, PlatformError> {
        #[cfg(all(feature = "wayland", feature = "x11"))]
        {
            let has = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
            if has("DISPLAY") && !has("WAYLAND_DISPLAY") && !has("WAYLAND_SOCKET") {
                return crate::x11::prepare(setup)
                    .map(|x11| Prepared::X11(Box::new(x11), crate::x11::DebugBuild::proof()));
            }
        }
        #[cfg(feature = "wayland")]
        return crate::wayland::prepare(setup).map(|layer| Prepared::Layer(Box::new(layer)));
        #[cfg(not(feature = "wayland"))]
        return crate::x11::prepare(setup)
            .map(|x11| Prepared::X11(Box::new(x11), crate::x11::DebugBuild::proof()));
    }

    /// Returns what posts to the event loop.
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
    fn waker(&self) -> Waker {
        match self {
            Prepared::Winit(prepared) => prepared.waker(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Prepared::Layer(prepared) => prepared.waker(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Prepared::X11(prepared, _) => prepared.waker(),
        }
    }

    /// Runs the app until it ends.
    fn run(self) -> Result<(), PlatformError> {
        match self {
            Prepared::Winit(prepared) => prepared.run(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Prepared::Layer(prepared) => prepared.run(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Prepared::X11(prepared, _) => prepared.run(),
        }
    }
}

/// Returns whether a window of this program can need a frame of the app, which
/// only the Wayland backend of this crate draws.
#[doc(hidden)]
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub fn draws_frames() -> bool {
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    return cfg!(debug_assertions) || layer_made();
    #[cfg(not(all(feature = "wayland", target_os = "linux")))]
    false
}

/// The environment variable that lets a debug build with an ordinary first
/// window run without the windowing library.
#[cfg(all(feature = "_window", target_os = "linux"))]
const BACKEND_ENVIRONMENT: &str = "SMUDGE_BACKEND";

/// Returns whether ordinary windows open on a connection of this crate.
/// An unset or empty [`BACKEND_ENVIRONMENT`] leaves them to the windowing library,
/// and so does a release build, which would otherwise carry both backends for
/// every app.
///
/// # Errors
///
/// Returns [`PlatformError::Backend`] when the variable holds an unknown value.
#[cfg(all(feature = "_window", target_os = "linux"))]
fn wants_native() -> Result<bool, PlatformError> {
    if !cfg!(debug_assertions) {
        return Ok(false);
    }
    match std::env::var(BACKEND_ENVIRONMENT).ok().as_deref() {
        None | Some("") => Ok(false),
        Some("native") => Ok(true),
        Some(value) => Err(BackendError::new(
            "the window system could not be chosen",
            format!("{BACKEND_ENVIRONMENT} is set to {value:?}; expected native"),
        )
        .into()),
    }
}

/// Gathers what the app runs with on a window of this crate, where the
/// environment can choose the renderer and the desktop its theme.
#[cfg(all(feature = "_window", not(target_os = "android")))]
fn setup<E: IntoElement + 'static>(
    options: WindowOptions,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<Setup, PlatformError> {
    let mut setup = Setup::new(options, build, configure)?;
    setup.renderer = setup.renderer.with_env_override()?;
    #[cfg(not(target_family = "wasm"))]
    {
        setup.desktop_theme = Some(Locations::from_env(|key| std::env::var_os(key)));
    }
    Ok(setup)
}

#[cfg(all(test, feature = "_window"))]
#[path = "window_tests.rs"]
mod tests;
