//! The run loop: when frames run, and what each one does.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::ops::ControlFlow as ScriptFlow;
use std::rc::Rc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use smudge_core::app::FrameOutput;
use smudge_core::app::{App, AppConfig, FrameStats};
use smudge_core::element::IntoElement;
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::geometry::PixelRect;
use smudge_core::geometry::{Rect, Size};
use smudge_core::input::InputEvent;
use smudge_core::theme::ColorValue;
use smudge_core::window::{Cursor, WindowCommand, WindowState as Geometry};
use web_time::Instant;

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::{A11yDelivery, A11yWork, ReaderEvent};
use crate::backend::{Backend, BackendEvent, PlatformEvent, SurfaceInfo, SurfaceRequest, Waker};
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
use crate::desktop_theme::{Locations, watch::DesktopTheme};
use crate::error::PlatformError;
use crate::present::{Attempt, PresentStats, PresentStatsHandle, PresentedFrame, Presenter};
use crate::renderer::RendererChoice;
#[cfg(target_arch = "wasm32")]
use crate::web_appearance;
use crate::window::{EventHook, FrameHook, WindowOptions};

/// What an app runs with, before it has a surface.
#[cfg_attr(
    target_arch = "wasm32",
    expect(unreachable_pub, reason = "no other crate provides a window there")
)]
pub struct Setup {
    /// The settings the window opens with.
    pub(crate) options: WindowOptions,
    /// The renderer that presents, after the environment override.
    pub(crate) renderer: RendererChoice,
    /// Theme locations resolved before the app can change its working
    /// directory, when the app follows the desktop's theme.
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    pub(crate) desktop_theme: Option<Locations>,
    /// Creates the app and mounts its root.
    pub(crate) build: Build,
    /// The caller's setup, run once the app exists.
    pub(crate) configure: Configure,
    /// A frame script waiting for the window to open.
    pub(crate) script: Option<FrameScript>,
    /// What rebuilds the root after a hot patch, when the app was started
    /// from a view.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) remount: Option<Remount>,
}

#[cfg_attr(
    target_arch = "wasm32",
    expect(unreachable_pub, reason = "no other crate provides a window there")
)]
impl Setup {
    /// Gathers what an app runs with, which is what the functions that open a
    /// window take.
    ///
    /// Neither the environment nor a desktop theme has a say in it. A window
    /// from another crate brings a presenter of its own, so there the
    /// renderer and the damage overlay of the options have no effect.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::ClearColor`] when the clear color of the
    /// options is a translucent literal.
    pub fn new<E: IntoElement + 'static>(
        options: WindowOptions,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Result<Setup, PlatformError> {
        if matches!(options.clear_color, ColorValue::Literal(color) if !color.is_opaque()) {
            return Err(PlatformError::ClearColor);
        }
        Ok(Setup {
            renderer: options.renderer,
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            desktop_theme: None,
            options,
            build: Box::new(|config| App::new(config, build)),
            configure: Box::new(configure),
            script: None,
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            remount: None,
        })
    }
}

/// What creates an app, boxed so the run loop is not generic over its root.
pub(crate) type Build = Box<dyn FnOnce(AppConfig) -> App>;

/// The setup a caller runs on the new app.
pub(crate) type Configure = Box<dyn FnOnce(&mut App)>;

/// Runs before each scripted frame attempt, with the number of its step.
pub(crate) type BeforeFrame = dyn FnMut(u64, &mut App);

/// Runs after each scripted frame attempt, with the number of its step and
/// what it presented, or `None` when it presented nothing. Breaking ends the
/// script.
pub(crate) type AfterFrame = dyn FnMut(u64, &FrameStats, Option<PresentStats>) -> ScriptFlow<()>;

/// Pairs every frame attempt after the first with one step of a script.
pub(crate) struct FrameScript {
    pub(crate) before: Box<BeforeFrame>,
    pub(crate) after: Box<AfterFrame>,
    /// The number of the step the next attempt runs.
    pub(crate) next: u64,
    /// Whether `after` ended the script, so no further step runs.
    pub(crate) finished: bool,
}

impl FrameScript {
    /// Runs `before` and returns the step it began, or `None` when the script
    /// ended or the app has drawn no frame yet, which `initialized` tells.
    pub(crate) fn begin(&mut self, initialized: bool, app: &mut App) -> Option<u64> {
        if !initialized || self.finished {
            return None;
        }
        let step = self.next;
        (self.before)(step, app);
        Some(step)
    }

    /// Runs `after` for the step [`FrameScript::begin`] returned.
    pub(crate) fn complete(
        &mut self,
        step: u64,
        stats: &FrameStats,
        present: Option<PresentStats>,
    ) {
        self.finished = (self.after)(step, stats, present).is_break();
        self.next = step.saturating_add(1);
    }
}

/// Returns whether the next frame follows at once, because a script goes on or
/// the window has not presented as many frames as it was asked to.
pub(crate) fn request_immediate_redraw(
    presented: bool,
    below_frame_limit: bool,
    script: Option<&FrameScript>,
) -> bool {
    presented && script.map_or(below_frame_limit, |script| !script.finished)
}

/// The refresh period of a display whose rate is unknown.
pub(crate) const DEFAULT_PERIOD: Duration = Duration::from_nanos(16_666_667);

/// How far apart a window starts frames it cannot show, when only a present
/// would pace them. A browser paces every frame.
pub(crate) const UNSHOWN_PERIOD: Option<Duration> = if cfg!(target_arch = "wasm32") {
    None
} else {
    Some(DEFAULT_PERIOD)
};

/// When the window presents its next frame, and what counts as one.
pub(crate) struct Pacing {
    /// Whether the window has pixels to present to.
    ///
    /// A window without them, such as a minimized one, still runs its app's
    /// frames, but presents and counts none until it has an extent again.
    pub(crate) drawable: bool,
    /// How many frames to present before the window closes.
    pub(crate) frame_limit: Option<u64>,
    /// How many frames the window has presented.
    pub(crate) frames_presented: u64,
    /// How far apart the frames of an app that keeps itself awake are
    /// started, or `None` when the window system paces them itself.
    ///
    /// On Wayland the window asks for a frame callback before each present,
    /// so a redraw request waits for the compositor, and on the web the
    /// browser runs a redraw at its animation frame. Other window systems
    /// redraw as soon as asked, so an app with a tick would draw as fast as
    /// the CPU allows and the window spaces its frames by the display's
    /// refresh period instead.
    pub(crate) frame_period: Option<Duration>,
    /// When the next frame of an app that keeps itself awake is due, or the
    /// next attempt at a missed present, while the window waits for it.
    pub(crate) next_frame: Option<Instant>,
    /// Whether the window is covered, so its app's frames run without asking
    /// the GPU surface for a texture, and none is presented or counted.
    ///
    /// The window system reporting the window visible ends this. So do a
    /// resize and the window gaining the focus, in case that report never
    /// comes.
    pub(crate) covered: bool,
    /// Whether the last frame never reached the window, which then shows
    /// older content until a present succeeds.
    pub(crate) owed: bool,
    /// How many attempts in a row the surface missed, zero while the window
    /// is covered.
    pub(crate) misses: u32,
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
    pub(crate) fn resize(
        &mut self,
        physical: (u32, u32),
        changed: bool,
        apply: impl FnOnce(NonZeroU32, NonZeroU32) -> Result<(), PlatformError>,
    ) -> Result<bool, PlatformError> {
        let (Some(width), Some(height)) =
            (NonZeroU32::new(physical.0), NonZeroU32::new(physical.1))
        else {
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
    pub(crate) fn attempt<T>(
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
            #[cfg(any(feature = "gpu", test, not(target_arch = "wasm32")))]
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

    /// Returns whether the next frame has to show even when nothing in it
    /// changed, because the last one never did or because the window counts
    /// its frames to close after the last.
    #[cfg(not(target_arch = "wasm32"))]
    fn shows_unchanged(&self) -> bool {
        self.owed || self.frame_limit.is_some()
    }

    /// Returns whether to ask for the next frame at once, after one started
    /// at `started` and `presented` or not. When a `driven` window has to
    /// wait instead, this records when its next frame is due. For any other
    /// window that missed a present, it records when to attempt it again,
    /// after a wait that doubles with each miss up to about a second.
    pub(crate) fn schedule(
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
    pub(crate) fn retry(&self) -> Option<Instant> {
        self.next_frame.filter(|_| self.misses > 0)
    }

    /// Returns whether a missed present is due for its next attempt, which
    /// the caller asks for.
    pub(crate) fn retry_due(&mut self, now: Instant) -> bool {
        let due = wait_decision(self.retry(), now) == WaitDecision::Now;
        if due {
            self.next_frame = None;
        }
        due
    }

    /// Takes the window being covered, which then owes the frame it hides.
    #[cfg(any(feature = "gpu", test))]
    pub(crate) fn cover(&mut self) {
        self.covered = true;
        self.owed = true;
        self.misses = 0;
    }

    /// Takes the window coming back into view, and returns whether it owes a
    /// frame, which the caller asks for.
    #[cfg(any(feature = "gpu", test))]
    pub(crate) fn uncovered(&mut self) -> bool {
        self.covered = false;
        self.misses = 0;
        self.owed
    }

    /// Takes the surface going away, and with it every frame it waited for.
    fn lose_surface(&mut self) {
        self.next_frame = None;
        self.covered = false;
        self.misses = 0;
    }

    /// Returns whether the window presented as many frames as it may.
    pub(crate) fn reached_limit(&self) -> bool {
        self.frame_limit
            .is_some_and(|limit| self.frames_presented >= limit)
    }
}

pub(crate) fn script_redraw_allowed(script: Option<&FrameScript>, loop_exiting: bool) -> bool {
    script.is_none_or(|script| !loop_exiting && !script.finished)
}

/// What rebuilds an app's root after a hot patch, or says why the patched
/// view must not run.
#[cfg(all(feature = "hot-reload", target_os = "linux"))]
pub(crate) type Remount = Box<dyn FnMut(&mut App) -> Result<smudge_core::app::Remounted, String>>;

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
pub(crate) const FIRST_FRAME_HOLD: Duration = Duration::from_secs(1);

/// The run loop of one app: when its frames run and what they present.
///
/// It never blocks and starts nothing on its own. The window system's event
/// loop owns the thread, hands every [`BackendEvent`] to [`Driver::event`]
/// and every [`PlatformEvent`] to [`Driver::service`], calls
/// [`Driver::turn`] before it sleeps, and stops once [`Driver::closing`].
pub(crate) struct Driver {
    /// The app whose frames the window runs.
    pub(crate) app: App,
    /// Follows desktop sheets for the user's app, never for the devtools panel.
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    desktop_theme: Option<DesktopTheme>,
    /// The last reported geometry, including the size before maximization.
    geometry: Geometry,
    /// The renderer and presentation path the frames go through, while the
    /// window has a surface.
    presenter: Option<Presenter>,
    /// The renderer the next presenter uses.
    renderer: RendererChoice,
    /// Whether the next presenter tints what each frame repainted.
    show_damage: bool,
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
    /// The cursor the window last showed. The window asks for one only when
    /// it changes, so a hover that crosses nodes which show the same look
    /// costs no call into the window system.
    cursor: Cursor,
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
    app_woke: std::rc::Rc<std::cell::Cell<bool>>,
    /// Advances synchronously when a reader requests its initial tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    reader_generation: Arc<AtomicUsize>,
    /// The projection that builds the updates the adapter sends.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    a11y: smudge_a11y::Projection,
    /// Pending accessibility delivery for the current reader.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    delivery: A11yDelivery,
    /// What rebuilds the root after a hot patch.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    remount: Option<Remount>,
    /// When the event loop has to turn again without an event, or `None`
    /// to wait for one.
    wait: Option<Instant>,
    /// What the services of this crate run later, soonest first.
    deadlines: VecDeque<Deadline>,
    /// The window's title, which every new surface shows again.
    title: String,
    /// The window's icon, which every new surface shows again.
    icon: Option<smudge_core::image::Image>,
    /// How many deadlines were added, which names the next one.
    deadlines_added: u64,
    /// Whether the run is over.
    closing: bool,
    /// The first error that stopped the run.
    error: Option<PlatformError>,
    /// Posts to the event loop from any thread.
    waker: Waker,
    /// The window system. It is dropped last, after everything that draws
    /// to its window.
    pub(crate) backend: Backend,
}

/// Something a service of this crate runs at a later time.
struct Deadline {
    at: Instant,
    id: DeadlineId,
    on_due: Box<dyn FnOnce(&mut App)>,
}

/// Names a deadline, so it can be cancelled.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeadlineId(u64);

impl Driver {
    /// Creates the app and, when `backend` has a surface already, its
    /// presentation path.
    ///
    /// An app that starts without one is laid out at the size its options
    /// ask for until [`BackendEvent::SurfaceCreated`] tells the real one.
    pub(crate) fn open(
        setup: Setup,
        mut backend: Backend,
        waker: Waker,
        surface: Option<SurfaceInfo>,
    ) -> Result<Driver, PlatformError> {
        let Setup {
            mut options,
            renderer,
            ..
        } = setup;
        let (physical, scale, geometry) = match &surface {
            Some(surface) => (surface.size, surface.scale, surface.geometry),
            None => ((0, 0), 1.0, Geometry::default().with_size(options.size)),
        };
        let viewport = match &surface {
            Some(_) => logical_size(physical, scale),
            None => options.size,
        };
        let mut app = (setup.build)(AppConfig {
            viewport,
            scale,
            clear_color: options.clear_color,
            repaint: options.repaint,
        });
        #[cfg(not(any(target_family = "wasm", target_os = "android")))]
        let desktop_theme = setup.desktop_theme.map(|locations| {
            DesktopTheme::start(
                locations,
                &mut app,
                #[cfg(target_os = "linux")]
                {
                    let waker = waker.clone();
                    move || waker.post(PlatformEvent::DesktopThemeChanged)
                },
            )
        });
        app.set_window_state(geometry);
        app.set_clipboard(backend.clipboard(&waker));
        app.configure(setup.configure);

        backend.watch_appearance(&mut app, &waker);
        let motion_watcher_started = app.wants_system_reduced_motion();
        if motion_watcher_started {
            backend.watch_reduced_motion(&mut app, &waker);
        }

        // A message from another thread posts a wake to the event loop, so a
        // sending thread never polls and the window never does either.
        let remote = waker.clone();
        app.set_remote_waker(move || remote.wake());

        let redraw = backend.redraw_handle();
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        let app_woke = Rc::new(std::cell::Cell::new(false));
        app.set_wake_callback({
            #[cfg(any(
                feature = "_devtools",
                all(feature = "a11y", not(target_arch = "wasm32"))
            ))]
            let woke = Rc::clone(&app_woke);
            let redraw = Rc::clone(&redraw);
            move || {
                #[cfg(any(
                    feature = "_devtools",
                    all(feature = "a11y", not(target_arch = "wasm32"))
                ))]
                woke.set(true);
                redraw();
            }
        });
        #[cfg(feature = "_devtools")]
        let devtools = {
            if surface.is_some() {
                app.handle_event(InputEvent::WindowFocus(backend.focused()));
            }
            let mut devtools = crate::devtools::Devtools::new(&mut app, viewport, scale);
            devtools.start_repaint(options.repaint);
            let redraw = Rc::clone(&redraw);
            devtools.set_wake(move || redraw());
            devtools
        };

        let mut driver = Driver {
            app,
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            desktop_theme,
            geometry,
            presenter: None,
            renderer,
            show_damage: options.show_damage,
            stats: PresentStats::default(),
            stats_handle: options.stats.take(),
            on_frame: options.on_frame.take(),
            on_event: options.on_event.take(),
            script: setup.script,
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
            first_frame_hold: None,
            motion_watcher_started,
            pacing: Pacing {
                drawable: false,
                frame_limit: options.frame_limit,
                frames_presented: 0,
                frame_period: None,
                next_frame: None,
                covered: false,
                owed: false,
                misses: 0,
            },
            scale,
            physical,
            ime_area: None,
            ime_scale: scale,
            ime_purpose: smudge_core::input::ImePurpose::Normal,
            ime_off_for_passwords: false,
            ime_allowed: false,
            ime_held: false,
            cursor: Cursor::Default,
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
            reader_generation: backend.reader_generation(),
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            a11y: smudge_a11y::Projection::new(options.title.clone()),
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            delivery: A11yDelivery::default(),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            remount: setup.remount,
            wait: None,
            deadlines: VecDeque::new(),
            title: options.title,
            icon: options.icon,
            deadlines_added: 0,
            closing: false,
            error: None,
            waker,
            backend,
        };
        if let Some(surface) = surface {
            let size = driver.app.surface_size();
            let presenter = driver.presenter(size)?;
            driver.attach(surface, presenter);
        }
        Ok(driver)
    }

    /// Creates the presentation path of a surface of `size` physical pixels.
    fn presenter(&self, size: (u32, u32)) -> Result<Presenter, PlatformError> {
        self.backend
            .presenter(self.renderer, size, self.show_damage)
    }

    /// Starts presenting to a surface the window system opened. The app is
    /// laid out for its size already.
    fn attach(&mut self, surface: SurfaceInfo, presenter: Presenter) {
        self.geometry = surface.geometry;
        self.app.set_window_state(self.geometry);
        #[cfg(feature = "_devtools")]
        let presenter = {
            let mut presenter = presenter;
            presenter.set_overlay(self.devtools.is_open());
            presenter
        };
        #[cfg(feature = "gpu")]
        if let Some(handle) = &self.stats_handle {
            handle.set_adapter(presenter.adapter_summary());
        }
        self.presenter = Some(presenter);
        self.pacing.drawable = surface.size.0 > 0 && surface.size.1 > 0;
        self.pacing.frame_period = self.backend.frame_period();
        self.ime_off_for_passwords = surface.ime_off_for_passwords;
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
            self.first_frame_hold = surface.first_frame_hold;
            if self.first_frame_hold.is_none() {
                self.request_redraw();
            }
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
        self.request_redraw();
        self.dispatch(InputEvent::WindowFocus(self.backend.focused()));
    }

    /// Lets go of the surface and of everything the window showed, and keeps
    /// the app.
    ///
    /// The input focus and the pointer go with the surface. A held press, a
    /// composition, a hover and a file drag end here, because the events that
    /// would end them may never arrive.
    fn detach(&mut self) {
        for left in [
            InputEvent::WindowFocus(false),
            InputEvent::PointerLeft,
            InputEvent::FileHoverCancelled,
        ] {
            self.dispatch(left);
        }
        self.presenter = None;
        self.pacing.lose_surface();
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
            self.first_frame_hold = None;
        }
        self.ime_area = None;
        self.ime_purpose = smudge_core::input::ImePurpose::Normal;
        self.ime_allowed = false;
        self.cursor = Cursor::Default;
        self.cursor_visible = true;
        self.pointer_locked = false;
    }

    /// Handles one event of the window system, and [settles](Driver::settle).
    pub(crate) fn event(&mut self, event: BackendEvent) {
        let result = match event {
            BackendEvent::SurfaceCreated(surface) => {
                self.presenter(surface.size).map(|presenter| {
                    self.set_viewport(surface.size, surface.scale);
                    self.attach(surface, presenter);
                    self.backend.request(SurfaceRequest::Title(&self.title));
                    self.backend
                        .request(SurfaceRequest::Icon(self.icon.as_ref()));
                })
            }
            BackendEvent::SurfaceLost => {
                self.detach();
                Ok(())
            }
            BackendEvent::Configured {
                size,
                scale,
                maximized,
            } => self.resize(size, scale, maximized),
            BackendEvent::Rescaled {
                size,
                scale,
                maximized,
                position,
            } => {
                self.geometry.position = position;
                self.resize(size, scale, maximized)
            }
            BackendEvent::Moved(position) => {
                self.geometry.position = position;
                self.app.set_window_state(self.geometry);
                Ok(())
            }
            BackendEvent::Redraw => {
                let result = self.redraw();
                if result.is_ok() && self.finished() {
                    self.closing = true;
                }
                result
            }
            #[cfg(feature = "gpu")]
            BackendEvent::Covered(covered) => {
                if matches!(self.presenter, Some(Presenter::Gpu(_))) {
                    if covered {
                        self.pacing.cover();
                    } else if self.pacing.uncovered() {
                        self.request_redraw();
                    }
                }
                Ok(())
            }
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            BackendEvent::ColorScheme(scheme) => {
                self.app.set_system_color_scheme(Some(scheme));
                #[cfg(target_arch = "wasm32")]
                self.app.set_system_accent(web_appearance::accent());
                self.redraw_if_needed();
                Ok(())
            }
            BackendEvent::Input(inputs) => {
                if inputs.contains(&InputEvent::WindowFocus(true)) {
                    self.returned_to();
                }
                for input in inputs {
                    self.input(input);
                }
                self.update_ime(false);
                Ok(())
            }
            BackendEvent::Closed => {
                self.closing = true;
                Ok(())
            }
            BackendEvent::ConnectionLost(error) => {
                self.error = Some(error);
                self.closing = true;
                return;
            }
        };
        self.settle();
        if let Err(error) = result {
            self.fail(error);
        }
    }

    /// Runs the window commands the app queued and shows the cursor it asks
    /// for, which follows every event of the window system, one that never
    /// reached the driver included.
    ///
    /// The window system honors an interactive move or resize only during
    /// the press that started it, and a close must end the loop before the
    /// next event reaches the app.
    pub(crate) fn settle(&mut self) {
        self.apply_window_commands();
        self.update_cursor();
    }

    /// Handles what a service of this crate posted through the [`Waker`].
    pub(crate) fn service(&mut self, event: PlatformEvent) {
        match event {
            #[cfg(target_os = "linux")]
            PlatformEvent::DesktopThemeChanged => {
                if let Some(theme) = &mut self.desktop_theme
                    && theme.reload(&mut self.app)
                {
                    self.request_redraw();
                }
            }
            PlatformEvent::Wake => {
                if self.app.needs_frame() {
                    self.request_redraw();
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
            PlatformEvent::HotPatch(patch) => self.hot_patch(patch),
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
                apply_appearance(&mut self.app, report);
                if self.first_frame_hold.is_some() {
                    self.end_first_frame_hold();
                } else {
                    self.redraw_if_needed();
                }
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::RefreshAccent => {
                self.app.set_system_accent(web_appearance::accent());
                self.redraw_if_needed();
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::ContrastChanged(more) => {
                self.app.set_system_contrast(more);
                self.redraw_if_needed();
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
                self.app.set_system_reduced_motion(reduced);
                self.redraw_if_needed();
            }
        }
    }

    /// Runs what is due between two frames, and returns when to turn again
    /// if no event arrives before, or `None` to wait for one.
    ///
    /// The window system calls this after every batch of events, right
    /// before it sleeps.
    pub(crate) fn turn(&mut self) -> Option<Instant> {
        self.run_due_deadlines();
        if self.presenter.is_none() {
            self.app.deliver_messages();
        }
        self.wait_for_timers();
        self.apply_window_commands();
        self.update_cursor();
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        self.update_a11y(self.app_woke.get(), true);
        let deadline = self.deadlines.front().map(|deadline| deadline.at);
        self.wait.into_iter().chain(deadline).min()
    }

    /// Runs `on_due` with the app, under its root owner, once `at` has
    /// passed, between two frames and whether or not the window has a surface.
    ///
    /// Deadlines that are due together run in the order of their instants.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the services still sleep on threads of their own")
    )]
    pub(crate) fn add_deadline(
        &mut self,
        at: Instant,
        on_due: Box<dyn FnOnce(&mut App)>,
    ) -> DeadlineId {
        self.deadlines_added += 1;
        let id = DeadlineId(self.deadlines_added);
        let place = self.deadlines.partition_point(|other| other.at <= at);
        self.deadlines.insert(place, Deadline { at, id, on_due });
        id
    }

    /// Takes back a deadline, which then never runs. One that ran already is
    /// gone, so this does nothing.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the services still sleep on threads of their own")
    )]
    pub(crate) fn cancel_deadline(&mut self, id: DeadlineId) {
        self.deadlines.retain(|deadline| deadline.id != id);
    }

    /// Runs the deadlines that are due and asks for the frame they need.
    fn run_due_deadlines(&mut self) {
        if self.deadlines.is_empty() {
            return;
        }
        let now = self.app.now();
        let mut ran = false;
        while self
            .deadlines
            .front()
            .is_some_and(|deadline| deadline.at <= now)
            && let Some(deadline) = self.deadlines.pop_front()
        {
            self.app.configure(deadline.on_due);
            ran = true;
        }
        if ran {
            self.redraw_if_needed();
        }
    }

    /// Hands `input` to the app and asks for the frame it needs.
    pub(crate) fn input(&mut self, input: InputEvent) {
        self.dispatch(input);
        self.redraw_if_needed();
    }

    /// Returns whether the window has a surface.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_surface(&self) -> bool {
        self.presenter.is_some()
    }

    /// Returns whether the run is over, so no event has to arrive anymore.
    pub(crate) fn closing(&self) -> bool {
        self.closing
    }

    /// Ends the run and returns the error that stopped it, if one did.
    ///
    /// The app is dropped before this returns, so its cleanup has run by the
    /// time the caller reads the error.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn finish(mut self) -> Result<(), PlatformError> {
        self.error.take().map_or(Ok(()), Err)
    }

    /// Returns whether a composition event belongs to a composition that was
    /// dropped, for example one in a text field a remount replaced, because
    /// the input method is off. Such an event must reach no editor, and not
    /// the translator either, which would later report the composition's end
    /// to the widget that is composing by then.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn drops_composition(&self) -> bool {
        self.ime_held || !self.ime_allowed
    }

    /// Returns whether a widget holds the pointer lock and wants raw motion.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn pointer_locked(&self) -> bool {
        self.pointer_locked
    }

    /// Lends the devtools the clipboard the app uses.
    #[cfg(all(feature = "_devtools", target_arch = "wasm32"))]
    pub(crate) fn set_devtools_clipboard(
        &mut self,
        clipboard: Box<dyn smudge_core::clipboard::Clipboard>,
    ) {
        self.devtools.app.set_clipboard(clipboard);
    }

    /// Returns the number of physical pixels per logical pixel.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    /// Asks the window system for a frame.
    pub(crate) fn request_redraw(&self) {
        self.backend.request_redraw();
    }

    /// Asks for a frame when the app or the devtools have work for one.
    pub(crate) fn redraw_if_needed(&self) {
        if self.needs_frame() {
            self.request_redraw();
        }
    }

    /// Catches up on what changed while another window had the focus.
    fn returned_to(&mut self) {
        #[cfg(not(any(target_family = "wasm", target_os = "android")))]
        if let Some(theme) = &mut self.desktop_theme
            && theme.focused(&mut self.app)
        {
            self.request_redraw();
        }
        #[cfg(feature = "gpu")]
        if self.pacing.uncovered() {
            self.request_redraw();
        }
        // Windows and macOS announce no change of the reduced-motion setting
        // to the window, so a window that comes back to the front reads it
        // again, which is when a user who changed it returns.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if self.motion_watcher_started {
            self.backend
                .watch_reduced_motion(&mut self.app, &self.waker);
        }
    }

    /// Changes the size and the scale the app and the renderer work at.
    fn resize(
        &mut self,
        physical: (u32, u32),
        scale: f32,
        maximized: bool,
    ) -> Result<(), PlatformError> {
        self.geometry = observe_size(self.geometry, physical, scale, maximized);
        self.app.set_window_state(self.geometry);
        if !scale.is_finite() || scale <= 0.0 {
            return Ok(());
        }
        let changed = self.scale != scale || self.physical != physical;

        // The app learns the new viewport only after the presenter took the
        // new size, so a failed resize leaves the presenter and the app
        // consistent at the old size instead of an app whose next frame
        // reaches past the surface it renders onto.
        let Some(presenter) = &mut self.presenter else {
            return Ok(());
        };
        if !self.pacing.resize(physical, changed, |width, height| {
            presenter.resize(width, height)
        })? {
            return Ok(());
        }
        self.set_viewport(physical, scale);
        debug_assert_eq!(
            self.app.surface_size(),
            physical,
            "the app's surface size must match the resized surface and renderer"
        );
        self.request_redraw();
        Ok(())
    }

    /// Lays the app and the devtools out for a surface of `physical` pixels,
    /// all of which their next frame repaints.
    fn set_viewport(&mut self, physical: (u32, u32), scale: f32) {
        let viewport = logical_size(physical, scale);
        self.app.set_viewport(viewport, scale);
        #[cfg(feature = "_devtools")]
        self.devtools.set_viewport(viewport, scale);
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        if self.scale != scale {
            self.delivery.full = true;
        }
        self.scale = scale;
        self.physical = physical;
    }

    /// Runs one frame and presents it.
    ///
    /// When an [`WindowOptions::on_event`] hook is set, it injects its input
    /// first, so the frame shows it, and the run draws frames back to back
    /// like a run whose app has a tick. The first frame gets no injection:
    /// nothing real arrives before the app has drawn once, and a hit test
    /// before the first layout has no rectangles to hit.
    ///
    /// Without a surface nothing runs, and what changed waits for the next one.
    fn redraw(&mut self) -> Result<(), PlatformError> {
        if self.presenter.is_none() || !script_redraw_allowed(self.script.as_ref(), self.closing) {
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
        if self.first_frame_hold.is_some() {
            return Ok(());
        }
        if !self.motion_watcher_started && self.app.wants_system_reduced_motion() {
            self.motion_watcher_started = true;
            self.backend
                .watch_reduced_motion(&mut self.app, &self.waker);
        }
        if self.rendered
            && let Some(on_event) = &self.on_event
        {
            (on_event)(&mut self.app);
        }
        let script_step = self
            .script
            .as_mut()
            .and_then(|script| script.begin(self.rendered, &mut self.app));
        let paced = self.app.has_tick() || self.on_event.is_some() || self.script.is_some();
        let driven = paced || self.is_animating();
        // A frame the overlay alone asked for records nothing, or recording
        // a frame, which wakes the overlay, would ask for the next.
        #[cfg(feature = "_devtools")]
        let app_wanted =
            self.app_woke.get() || self.app.needs_frame() || paced || self.app.is_animating();
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        self.app_woke.set(false);
        #[cfg(feature = "_devtools")]
        let driven = driven && !std::mem::take(&mut self.toggled);
        #[cfg(feature = "_devtools")]
        self.devtools.apply_switches(&mut self.app);
        let started = self.app.now();
        self.pacing.next_frame = None;
        let output = self.app.frame();
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        let woke_during_frame = self.app_woke.get();
        self.rendered = true;
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            let now = Instant::now();
            if app_wanted {
                self.devtools.show_damage(output.damage, now);
            }
            self.devtools.fade(now);
        }
        // Timed apart, so the app's statistics never count the overlay.
        #[cfg(feature = "_devtools")]
        let overlay_start = Instant::now();
        #[cfg(feature = "_devtools")]
        let over = self.devtools.is_open().then(|| self.devtools.app.frame());
        #[cfg(feature = "_devtools")]
        let overlay_frame = overlay_start.elapsed();
        #[cfg(not(feature = "_devtools"))]
        let over: Option<smudge_core::app::FrameOutput<'_>> = None;
        let Some(presenter) = &mut self.presenter else {
            return Ok(());
        };
        #[cfg(not(target_arch = "wasm32"))]
        let whole = [PixelRect {
            x: 0,
            y: 0,
            width: self.physical.0,
            height: self.physical.1,
        }];
        #[cfg(not(target_arch = "wasm32"))]
        let output = if presenter.is_external() && self.pacing.shows_unchanged() {
            FrameOutput {
                damage: &whole,
                full: true,
                ..output
            }
        } else {
            output
        };
        let presented = self.pacing.attempt(driven, |driven| {
            presenter.render_and_present(&output, over.as_ref(), driven)
        })?;
        #[cfg(not(target_arch = "wasm32"))]
        if presenter.lost_surface() {
            self.detach();
            return Ok(());
        }
        let script = script_step.zip(self.script.as_mut());
        let handle = self.stats_handle.as_ref();
        observe_frame_attempt(
            script,
            self.app.stats(),
            presented.map(|(frame, _)| frame),
            |frame| {
                if let Some(handle) = handle {
                    handle.store(frame.stats, presenter.raster_pixels(frame));
                }
            },
        );
        #[cfg(feature = "_devtools")]
        if let Some((_, overlay_draw)) = presented {
            self.devtools.timing = crate::devtools::OverlayTiming {
                frame: overlay_frame,
                draw: overlay_draw,
            };
        }
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            self.devtools.capture_app_theme(&self.app);
            let paced = paced || self.is_animating();
            if app_wanted {
                self.devtools.record(
                    frame_record(self.app.stats(), presented.map(|(frame, _)| frame.stats)),
                    paced,
                );
            }
            self.devtools.show_bounds(&self.app, paced);
            let refresh = self.devtools.refresh_needed(app_wanted);
            self.devtools.inspect(&self.app, paced, refresh);
            self.devtools.observe(&self.app, paced, refresh);
            self.devtools.trace(&self.app, Instant::now(), paced);
        }
        let presented = presented.map(|(frame, _)| frame.stats);
        if let Some(stats) = presented {
            self.stats = stats;
            if let Some(on_frame) = &self.on_frame {
                on_frame(self.app.stats().clone(), stats);
            }
        }
        self.update_ime(true);
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        {
            self.apply_window_title();
            self.update_a11y(woke_during_frame, false);
        }
        // A spring the frame set moving keeps the frames coming, and one
        // that arrived in it lets the window go idle. A transition the frame
        // mounted starts the watcher now, before its first motion.
        let driven = paced || self.is_animating();
        if !self.motion_watcher_started && self.app.wants_system_reduced_motion() {
            self.motion_watcher_started = true;
            self.backend
                .watch_reduced_motion(&mut self.app, &self.waker);
        }
        if self.script.is_some() && self.finished() {
            return Ok(());
        }
        if self.pacing.schedule(
            presented.is_some(),
            driven,
            self.script.as_ref(),
            started,
            self.app.now(),
        ) {
            self.request_redraw();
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
    ///
    /// Without a surface there are no frames, so a tick, an event hook and a
    /// spring stand still. The timers go on, and one that is due again at
    /// once waits for the time a frame would take. On a window from another
    /// crate they wait for the next surface, and what came due by then runs
    /// before its first frame.
    fn wait_for_timers(&mut self) {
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
        match hold_decision(self.first_frame_hold, self.app.now()) {
            HoldDecision::Free => {}
            HoldDecision::Until(deadline) => {
                // Nothing of the app runs during the hold: a paced app would
                // sleep past the deadline, and a timer due at once would ask
                // for a redraw the hold answers with nothing.
                self.wait = Some(deadline);
                return;
            }
            HoldDecision::Over => {
                self.end_first_frame_hold();
                return;
            }
        }
        let shown = self.presenter.is_some();
        if !shown && self.backend.timers_need_surface() {
            self.wait = None;
            return;
        }
        if shown && self.driven() {
            let decision = wait_decision(self.pacing.next_frame, self.app.now());
            if decision == WaitDecision::Now {
                self.pacing.next_frame = None;
                self.request_redraw();
            }
            self.wait = frame_flow(decision);
            return;
        }
        if self.pacing.retry_due(self.app.now()) {
            self.request_redraw();
        }
        if wait_decision(self.next_deadline(), self.app.now()) == WaitDecision::Now {
            self.run_due_timers();
            if self.needs_frame() {
                self.request_redraw();
            }
        }
        let deadline = [self.next_deadline(), self.pacing.retry()]
            .into_iter()
            .flatten()
            .min();
        match wait_decision(deadline, self.app.now()) {
            WaitDecision::Now if shown => self.request_redraw(),
            WaitDecision::Now => self.wait = Some(self.app.now() + DEFAULT_PERIOD),
            WaitDecision::Until(deadline) => {
                self.wait = Some(deadline);
            }
            WaitDecision::Wait => self.wait = None,
        }
    }

    /// Records `error` and stops the event loop.
    fn fail(&mut self, error: PlatformError) {
        if self.error.is_none() {
            self.error = Some(error);
        }
        self.closing = true;
    }

    /// Applies a hot patch, remounts the root through the patched view and
    /// redraws, then answers the builder and tells the devtools how it went.
    /// With the devtools' "keep the tree" switch on, it applies the patch
    /// without remounting.
    ///
    /// A patch that arrives once the run is closing is refused, because a
    /// close request or a close command queued before it has ended the app.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    fn hot_patch(&mut self, patch: crate::hot::Patch) {
        if self.closing {
            patch.refuse("the app is closing");
            return;
        }
        let Some(mut remount) = self.remount.take() else {
            patch.refuse("the app was not started from a view");
            return;
        };
        #[cfg(feature = "_devtools")]
        let keep = self.devtools.keeps_tree();
        #[cfg(not(feature = "_devtools"))]
        let keep = false;
        let started = Instant::now();
        let mut remounted = None;
        let outcome = patch.apply(|| {
            if !keep {
                remounted = Some(remount(&mut self.app)?);
            }
            self.app.run_hot_patch_hooks();
            self.update_ime(false);
            self.request_redraw();
            Ok(())
        });
        self.remount = Some(remount);
        #[cfg(feature = "_devtools")]
        self.devtools.record_hot(match outcome {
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
        self.devtools.record_hot(match build {
            crate::hot::Build::Started => smudge_devtools::HotEvent::Building,
            crate::hot::Build::Failed(reason) => smudge_devtools::HotEvent::BuildFailed(reason),
        });
        #[cfg(not(feature = "_devtools"))]
        let _ = build;
    }

    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    fn handle_a11y_event(&mut self, generation: usize, event: ReaderEvent) {
        if self.delivery.event(
            &mut self.app,
            &self.a11y,
            &self.reader_generation,
            generation,
            event,
        ) {
            self.redraw_if_needed();
        }
    }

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
        self.backend.request(SurfaceRequest::Show);
        self.request_redraw();
    }

    /// Hands `input` to the app, or to the devtools overlay when the
    /// devtools route it there, and shows or hides the overlay when the
    /// input was its key.
    pub(crate) fn dispatch(&mut self, input: InputEvent) {
        #[cfg(feature = "_devtools")]
        if self.devtools.dispatch(&mut self.app, input) {
            if let Some(presenter) = &mut self.presenter {
                presenter.set_overlay(self.devtools.is_open());
            }
            self.toggled = true;
            self.request_redraw();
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
            self.title = title;
            if self.presenter.is_some() {
                self.backend.request(SurfaceRequest::Title(&self.title));
            }
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            {
                self.a11y.set_title(self.title.clone());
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
    ///
    /// Without a surface a title and an icon wait for the next one, and of
    /// the commands only a close is carried out.
    fn apply_window_commands(&mut self) {
        let shown = self.presenter.is_some();
        if let Some(icon) = self.app.take_window_icon() {
            self.icon = icon;
            if shown {
                self.backend
                    .request(SurfaceRequest::Icon(self.icon.as_ref()));
            }
        }
        for command in self.app.take_window_commands() {
            match command {
                WindowCommand::Move | WindowCommand::Resize(_) if shown => {
                    if self.backend.request(SurfaceRequest::Command(command)) {
                        self.release_press();
                    }
                }
                WindowCommand::ToggleMaximize if shown => {
                    self.backend.request(SurfaceRequest::Command(command));
                    self.geometry.maximized = self.backend.maximized();
                    self.app.set_window_state(self.geometry);
                }
                WindowCommand::Close => {
                    // Ending the loop on the web would tear down the page's
                    // input handling, and a page cannot close itself.
                    if cfg!(not(target_arch = "wasm32")) {
                        self.closing = true;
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
    pub(crate) fn update_cursor(&mut self) {
        if self.presenter.is_none() {
            return;
        }
        #[cfg(feature = "_devtools")]
        let cursor = self.devtools.cursor(&self.app);
        #[cfg(not(feature = "_devtools"))]
        let cursor = self.app.cursor();
        let requested = self.app.pointer_locked();
        if requested != self.pointer_locked
            && self.backend.request(SurfaceRequest::PointerLock(requested))
        {
            self.pointer_locked = requested;
        }
        let visible = !self.pointer_locked && cursor != Cursor::Hidden;
        if visible != self.cursor_visible {
            self.cursor_visible = visible;
            self.backend.request(SurfaceRequest::CursorVisible(visible));
        }
        let shape = match cursor {
            Cursor::Hidden => Cursor::Default,
            shape => shape,
        };
        if shape != self.cursor {
            self.cursor = shape;
            self.backend.request(SurfaceRequest::Cursor(shape));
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
    pub(crate) fn update_ime(&mut self, after_frame: bool) {
        if self.presenter.is_none() {
            return;
        }
        if self.app.take_ime_reset() {
            if self.ime_allowed {
                self.ime_allowed = false;
                self.backend.request(SurfaceRequest::ImeAllowed(false));
            }
            self.ime_area = None;
            self.ime_held = true;
            self.request_redraw();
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
            self.backend.request(SurfaceRequest::ImePurpose(purpose));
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
        if area.is_some() != self.ime_allowed {
            self.ime_allowed = area.is_some();
            self.backend
                .request(SurfaceRequest::ImeAllowed(self.ime_allowed));
        }
        if let Some(area) = area {
            self.backend.request(SurfaceRequest::ImeArea(area));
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
        if self.presenter.is_none() {
            return;
        }
        match self.delivery.work(
            &self.app,
            app_woke,
            before_wait,
            !before_wait && app_woke && self.driven(),
        ) {
            A11yWork::Idle => {}
            A11yWork::Redraw => {
                if self.rendered && !self.driven() {
                    self.request_redraw();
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
                    self.backend.update_a11y(|| {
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

/// Completes the script's step for a frame attempt, then hands the frame to
/// `publish` when it was presented.
pub(crate) fn observe_frame_attempt(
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
pub(crate) fn apply_appearance(app: &mut App, report: crate::color_scheme::Appearance) {
    app.set_system_color_scheme(report.scheme);
    app.set_system_accent(report.accent);
    app.set_system_contrast(report.contrast);
}

/// Keeps the last usable restore size through maximization and minimization.
pub(crate) fn observe_size(
    mut geometry: Geometry,
    physical: (u32, u32),
    scale: f32,
    maximized: bool,
) -> Geometry {
    geometry.maximized = maximized;
    if !maximized && scale.is_finite() && scale > 0.0 && physical.0 > 0 && physical.1 > 0 {
        geometry.size = logical_size(physical, scale);
    }
    geometry
}

/// Converts a physical size to logical pixels for `scale`.
pub(crate) fn logical_size(physical: (u32, u32), scale: f32) -> Size {
    Size {
        width: physical.0 as f32 / scale,
        height: physical.1 as f32 / scale,
    }
}

/// Returns when the next frame should start, given that the last one
/// started at `started` and frames start `period` apart, or `None` when it
/// is due already.
///
/// A frame that ran late starts the next one at once, and only one: the
/// schedule does not try to catch up with frames it missed.
pub(crate) fn next_frame_at(started: Instant, period: Duration, now: Instant) -> Option<Instant> {
    let at = started + period;
    (at > now).then_some(at)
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
pub(crate) enum HoldDecision {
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
pub(crate) fn hold_decision(hold: Option<Instant>, now: Instant) -> HoldDecision {
    match hold {
        Some(until) if until > now => HoldDecision::Until(until),
        Some(_) => HoldDecision::Over,
        None => HoldDecision::Free,
    }
}

/// What the window does about the next timer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum WaitDecision {
    /// A timer is already due: run the frame that fires it now.
    Now,
    /// Sleep until the soonest timer fires.
    Until(Instant),
    /// No timer is scheduled: wait for events.
    Wait,
}

/// Decides what the window does about the next timer due at `deadline`.
pub(crate) fn wait_decision(deadline: Option<Instant>, now: Instant) -> WaitDecision {
    match deadline {
        Some(deadline) if deadline <= now => WaitDecision::Now,
        Some(deadline) => WaitDecision::Until(deadline),
        None => WaitDecision::Wait,
    }
}

/// Returns when a window that draws its own frames has to wake for the next
/// one, given when that frame is due, or `None` to wait for events.
///
/// A frame that is due, or none at all, waits for events: the redraw the
/// window asked for wakes the loop when the display takes the frame. A
/// deadline left over from an earlier frame would already have passed, and
/// the loop would wake at once again and again until then.
pub(crate) fn frame_flow(decision: WaitDecision) -> Option<Instant> {
    match decision {
        WaitDecision::Until(at) => Some(at),
        WaitDecision::Now | WaitDecision::Wait => None,
    }
}

/// The record the devtools keep of one frame: the app's `frame` statistics,
/// and `presented`, the statistics of its present, or `None` when it was
/// skipped. The raster time is taken as the renderer reports it, so on the GPU
/// it includes any overlay drawn.
#[cfg(feature = "_devtools")]
pub(crate) fn frame_record(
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "driver_tests.rs"]
mod tests;
