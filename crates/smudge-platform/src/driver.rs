//! The run loop: when frames run, and what each one does.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::ops::ControlFlow as ScriptFlow;
use std::time::Duration;

use smudge_core::app::{App, AppConfig, FrameStats};
use smudge_core::element::IntoElement;
use smudge_core::geometry::Size;
use smudge_core::input::InputEvent;
use smudge_core::theme::ColorValue;
use smudge_core::window::WindowState as Geometry;
use web_time::Instant;

use crate::backend::{Backend, BackendEvent, PlatformEvent, SurfaceInfo, Waker};
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
use crate::desktop_theme::{Locations, watch::DesktopTheme};
use crate::error::PlatformError;
use crate::present::{Attempt, PresentStats, PresentedFrame};
use crate::renderer::RendererChoice;
#[cfg(target_arch = "wasm32")]
use crate::web_appearance;
use crate::window::WindowOptions;

mod pane;

pub(crate) use pane::Pane;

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
    /// window is a translucent literal.
    pub fn new<E: IntoElement + 'static>(
        options: WindowOptions,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Result<Setup, PlatformError> {
        if matches!(options.window.clear_color, ColorValue::Literal(color) if !color.is_opaque()) {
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
    /// The app's window, which is dropped after the app.
    pub(crate) pane: Pane,
    /// Follows desktop sheets for the user's app, never for the devtools panel.
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    desktop_theme: Option<DesktopTheme>,
    /// Whether the watcher of the system's reduced-motion setting runs.
    motion_watcher_started: bool,
    /// What rebuilds the root after a hot patch.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    remount: Option<Remount>,
    /// What the services of this crate run later, soonest first.
    deadlines: VecDeque<Deadline>,
    /// How many deadlines were added, which names the next one.
    deadlines_added: u64,
    /// Whether the run is over.
    closing: bool,
    /// The first error that stopped the run.
    error: Option<PlatformError>,
    /// Posts to the event loop from any thread.
    waker: Waker,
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
            options, renderer, ..
        } = setup;
        let (physical, scale, geometry) = match &surface {
            Some(surface) => (surface.size, surface.scale, surface.geometry),
            None => (
                (0, 0),
                1.0,
                Geometry::default().with_size(options.window.size),
            ),
        };
        let viewport = match &surface {
            Some(_) => logical_size(physical, scale),
            None => options.window.size,
        };
        let mut app = (setup.build)(AppConfig {
            viewport,
            scale,
            clear_color: options.window.clear_color,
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
        #[cfg(not(target_os = "android"))]
        backend.lend_handles(app.root_surface());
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

        let pane = Pane::new(
            &mut app,
            backend,
            options,
            renderer,
            setup.script,
            (physical, scale, geometry),
            #[cfg(feature = "_devtools")]
            surface.is_some(),
        );
        let mut driver = Driver {
            app,
            pane,
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            desktop_theme,
            motion_watcher_started,
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            remount: setup.remount,
            deadlines: VecDeque::new(),
            deadlines_added: 0,
            closing: false,
            error: None,
            waker,
        };
        if let Some(surface) = surface {
            let Driver { app, pane, .. } = &mut driver;
            let presenter = pane.presenter(app.surface_size())?;
            pane.attach(app, surface, presenter);
        }
        Ok(driver)
    }

    /// Handles one event of the window system, and [settles](Driver::settle).
    pub(crate) fn event(&mut self, event: BackendEvent) {
        let Driver { app, pane, .. } = self;
        let result = match event {
            BackendEvent::Redraw => self.redraw(),
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            BackendEvent::ColorScheme(scheme) => {
                app.set_system_color_scheme(Some(scheme));
                #[cfg(target_arch = "wasm32")]
                app.set_system_accent(web_appearance::accent());
                pane.redraw_if_needed(app);
                Ok(())
            }
            BackendEvent::Input(mut inputs) => {
                if inputs
                    .iter()
                    .any(|input| matches!(input, InputEvent::WindowFocus(true)))
                {
                    self.returned_to();
                }
                for input in inputs.drain(..) {
                    self.input(input);
                }
                self.pane.spare_inputs = inputs;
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
            surface => pane.surface_event(app, surface),
        };
        self.settle();
        if let Err(error) = result {
            self.fail(error);
        }
    }

    /// Runs one frame, and ends the run after the last one it may present.
    fn redraw(&mut self) -> Result<(), PlatformError> {
        if self.pane.draws(self.closing) {
            self.watch_motion();
            if let Some(drawn) = self.pane.redraw(&mut self.app)? {
                self.watch_motion();
                self.pane.schedule(&self.app, &drawn);
            }
        }
        self.closing |= self.pane.finished();
        Ok(())
    }

    /// Starts following the system's reduced-motion setting once the app has
    /// a use for it, which is before the first motion of a transition that
    /// the last frame mounted.
    fn watch_motion(&mut self) {
        if !self.motion_watcher_started && self.app.wants_system_reduced_motion() {
            self.motion_watcher_started = true;
            self.pane
                .backend
                .watch_reduced_motion(&mut self.app, &self.waker);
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
        self.closing |= self.pane.apply_window_commands(&mut self.app);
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
            PlatformEvent::A11y(generation, event) => {
                self.pane
                    .handle_a11y_event(&mut self.app, generation, event);
            }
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
                if self.pane.first_frame_hold.is_some() {
                    self.pane.end_first_frame_hold();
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
        let Driver { app, pane, .. } = self;
        if pane.presenter.is_none() {
            app.deliver_messages();
        }
        let wait = pane.wait_for_timers(app);
        self.settle();
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        {
            let app_woke = self.pane.app_woke.get();
            self.pane.update_a11y(&mut self.app, app_woke, true);
        }
        let deadline = self.deadlines.front().map(|deadline| deadline.at);
        wait.into_iter().chain(deadline).min()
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
        self.pane.input(&mut self.app, input);
    }

    /// Hands `input` to the app, or to the devtools overlay.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn dispatch(&mut self, input: InputEvent) {
        self.pane.dispatch(&mut self.app, input);
    }

    /// Asks the window system for a frame.
    pub(crate) fn request_redraw(&self) {
        self.pane.request_redraw();
    }

    /// Asks for a frame when the app or the devtools have work for one.
    pub(crate) fn redraw_if_needed(&self) {
        self.pane.redraw_if_needed(&self.app);
    }

    /// Shows the cursor the app asks for, and locks or frees the pointer.
    pub(crate) fn update_cursor(&mut self) {
        self.pane.update_cursor(&mut self.app);
    }

    /// Reports the focused text to the input method.
    pub(crate) fn update_ime(&mut self, after_frame: bool) {
        self.pane.update_ime(&mut self.app, after_frame);
    }

    /// Returns whether a composition event has to reach no editor.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn drops_composition(&self) -> bool {
        self.pane.drops_composition()
    }

    /// Returns whether the window has a surface.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_surface(&self) -> bool {
        self.pane.presenter.is_some()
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

    /// Returns whether a widget holds the pointer lock and wants raw motion.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn pointer_locked(&self) -> bool {
        self.pane.pointer_locked
    }

    /// Lends the devtools the clipboard the app uses.
    #[cfg(all(feature = "_devtools", target_arch = "wasm32"))]
    pub(crate) fn set_devtools_clipboard(
        &mut self,
        clipboard: Box<dyn smudge_core::clipboard::Clipboard>,
    ) {
        self.pane.devtools.app.set_clipboard(clipboard);
    }

    /// Returns the number of physical pixels per logical pixel.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn scale(&self) -> f32 {
        self.pane.scale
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
        if self.pane.pacing.uncovered() {
            self.request_redraw();
        }
        // Windows and macOS announce no change of the reduced-motion setting
        // to the window, so a window that comes back to the front reads it
        // again, which is when a user who changed it returns.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if self.motion_watcher_started {
            self.pane
                .backend
                .watch_reduced_motion(&mut self.app, &self.waker);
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
        let keep = self.pane.devtools.keeps_tree();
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
        self.pane.devtools.record_hot(match outcome {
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
        self.pane.devtools.record_hot(match build {
            crate::hot::Build::Started => smudge_devtools::HotEvent::Building,
            crate::hot::Build::Failed(reason) => smudge_devtools::HotEvent::BuildFailed(reason),
        });
        #[cfg(not(feature = "_devtools"))]
        let _ = build;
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
