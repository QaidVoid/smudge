//! The run loop: when frames run, and what each one does.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::ops::ControlFlow as ScriptFlow;
#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use std::rc::Rc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::Arc;
use std::time::Duration;

#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use smudge_core::app::RepaintMode;
use smudge_core::app::{App, AppConfig, FrameStats};
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::diagnostics::warn;
use smudge_core::element::IntoElement;
use smudge_core::geometry::Size;
use smudge_core::input::InputEvent;
use smudge_core::theme::ColorValue;
use smudge_core::timer::Clock;
#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use smudge_core::widget::panel;
#[cfg(all(
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use smudge_core::window::OutputId;
use smudge_core::window::{
    Activity, Capability, Output, SurfaceId, SurfaceRole, WindowAttributes, WindowCommand,
    WindowState as Geometry,
};
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::window::{SurfaceError, SurfaceState, WindowChange};
use web_time::Instant;

use crate::backend::{Backend, BackendEvent, PlatformEvent, SurfaceInfo, Waker};
#[cfg(all(
    feature = "_window",
    not(any(target_family = "wasm", target_os = "android"))
))]
use crate::desktop_theme::{Locations, watch::DesktopTheme};
use crate::error::PlatformError;
use crate::present::{Attempt, PresentStats, PresentedFrame};
use crate::renderer::RendererChoice;
#[cfg(all(feature = "wayland", target_os = "linux"))]
use crate::wayland::lock::{self, LockState};
#[cfg(target_arch = "wasm32")]
use crate::web_appearance;
#[cfg(all(feature = "wayland", target_os = "linux"))]
use crate::window::ClientFrame;
use crate::window::{RunUntil, WindowOptions};
#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use crate::{
    backend::embedded::{EmbeddedWindow, Host},
    embed::HostRequest,
    present::Presenter,
};
#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use crate::{present::PresentStatsHandle, window::FrameHook};
#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use smudge_core::app::FrameOutput;

#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
pub(crate) mod fit;
pub(crate) mod pane;

#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use fit::Fit;
pub(crate) use pane::Pane;
use pane::{Drawn, Pace};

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
    #[cfg(all(
        feature = "_window",
        not(any(target_family = "wasm", target_os = "android"))
    ))]
    pub(crate) desktop_theme: Option<Locations>,
    /// Creates the app and mounts its root.
    pub(crate) build: Build,
    /// The caller's setup, run once the app exists.
    pub(crate) configure: Configure,
    /// A frame script waiting for the window to open.
    pub(crate) script: Option<FrameScript>,
    /// What rebuilds the root after a hot patch, when the app was started
    /// from a view.
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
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
    /// Returns [`PlatformError::ClearColor`] when the clear color of an
    /// ordinary window is a translucent literal. The surfaces of a desktop shell
    /// take one.
    pub fn new<E: IntoElement + 'static>(
        options: WindowOptions,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Result<Setup, PlatformError> {
        if is_translucent(&options.window) {
            return Err(PlatformError::ClearColor);
        }
        Ok(Setup {
            renderer: options.renderer,
            #[cfg(all(
                feature = "_window",
                not(any(target_family = "wasm", target_os = "android"))
            ))]
            desktop_theme: None,
            options,
            build: Box::new(|config, prepare| {
                App::prepared(config, Clock::system(), prepare, build)
            }),
            configure: Box::new(configure),
            script: None,
            #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
            remount: None,
        })
    }
}

/// What creates an app, boxed so the run loop is not generic over its root. It
/// runs the given setup before the build of the root.
pub(crate) type Build = Box<dyn FnOnce(AppConfig, &dyn Fn(&mut App)) -> App>;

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
    /// The limit that the wait for the next frame keeps to, and when that
    /// frame is due.
    pub(crate) limited: Option<(Spacing, Instant)>,
}

/// How far apart the frames of an app with a limit start.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Spacing {
    apart: Duration,
    /// The time from one refresh of the display to the next, if it is known.
    refresh: Option<Duration>,
}

impl Spacing {
    /// Returns the smallest whole number of refreshes that keeps to `limit`
    /// frames a second, or `None` on a display that is no faster. Rates within
    /// one percent count as the same.
    pub(crate) fn new(limit: f32, refresh_rate: Option<f32>) -> Option<Spacing> {
        let limit = f64::from(limit);
        let Some(rate) = refresh_rate.filter(|rate| rate.is_finite() && *rate >= 1.0) else {
            return Some(Spacing {
                apart: Duration::from_secs_f64(limit.recip()),
                refresh: None,
            });
        };
        let rate = f64::from(rate);
        let refreshes = (rate / limit * 0.99).ceil();
        (refreshes > 1.0).then(|| Spacing {
            apart: Duration::from_secs_f64(refreshes / rate),
            refresh: Some(Duration::from_secs_f64(rate.recip())),
        })
    }

    /// Returns when the frame that started at `started` counts as due, given
    /// that it was planned for `due`. That is the plan, unless the frame shows
    /// that the display's refreshes lie elsewhere or that one was missed.
    ///
    /// A `paced` frame that starts long before its refresh did not wait for the
    /// display, which had taken the last one already. It tells nothing about
    /// the refreshes.
    fn settle(self, due: Instant, started: Instant, paced: bool) -> Instant {
        let kept = match self.refresh {
            Some(refresh) if paced => started + refresh / 4 < due,
            Some(refresh) => started < due + refresh / 2,
            None => started < due + self.apart,
        };
        if kept { due } else { started }
    }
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
            #[cfg(any(feature = "gpu", all(test, feature = "_window")))]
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
    ///
    /// With a `limit`, the frames of a driven window start that far apart,
    /// counted from when the last one was due, so that a late one does not move
    /// those after it. Where the display paces them, the wait ends early, so
    /// that the request for the refresh that is due comes in time. An attempt
    /// at a missed present is not limited.
    pub(crate) fn schedule(
        &mut self,
        presented: bool,
        driven: bool,
        limit: Option<Spacing>,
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
        let period = self
            .frame_period
            .or(if shown { None } else { UNSHOWN_PERIOD });
        let last = self.limited.take();
        self.next_frame = match limit.filter(|_| self.misses == 0) {
            Some(limit) => {
                let paced = period.is_none();
                let due = last.map_or(started, |(_, due)| limit.settle(due, started, paced))
                    + limit.apart.max(period.unwrap_or_default());
                self.limited = Some((limit, due));
                let early = match limit.refresh {
                    _ if !paced => Duration::ZERO,
                    Some(refresh) => refresh / 2,
                    None => limit.apart / 8,
                };
                Some(due - early).filter(|at| *at > now)
            }
            None => period.and_then(|period| next_frame_at(started, period, now)),
        };
        self.next_frame.is_none()
    }

    /// Takes a frame that starts now. One that comes while the window still
    /// waits for the next, as after input, begins the distances anew.
    pub(crate) fn begin(&mut self) {
        if self.next_frame.take().is_some() {
            self.limited = None;
        }
    }

    /// Ends the wait for the next frame when `limit` allows it sooner than the
    /// one that the wait keeps to, and returns whether it did. The caller then
    /// asks for the frame.
    pub(crate) fn loosen(&mut self, limit: Option<Spacing>) -> bool {
        let Some((kept, _)) = self.limited else {
            return false;
        };
        if limit.is_some_and(|limit| limit.apart >= kept.apart) {
            return false;
        }
        self.limited = None;
        self.next_frame.take().is_some()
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
    #[cfg(any(feature = "gpu", all(test, feature = "_window")))]
    pub(crate) fn cover(&mut self) {
        self.covered = true;
        self.owed = true;
        self.misses = 0;
    }

    /// Takes the window coming back into view, and returns whether it owes a
    /// frame, which the caller asks for.
    #[cfg(any(feature = "gpu", all(test, feature = "_window")))]
    pub(crate) fn uncovered(&mut self) -> bool {
        self.covered = false;
        self.misses = 0;
        self.owed
    }

    /// Takes the surface going away, and with it every frame it waited for.
    fn lose_surface(&mut self) {
        self.next_frame = None;
        self.limited = None;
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

/// Returns the extent in physical pixels, the scale and the geometry of a window
/// that opens with `surface`, or of one with `attributes` that has none yet.
fn placed(
    surface: Option<&SurfaceInfo>,
    attributes: &WindowAttributes,
) -> ((u32, u32), f32, Geometry) {
    match surface {
        Some(surface) => (surface.size, surface.scale, surface.geometry),
        None => {
            let mut geometry = Geometry::default().with_size(attributes.size);
            geometry.resizable = attributes.resizable;
            ((0, 0), 1.0, geometry)
        }
    }
}

/// Refuses a first `window` that a backend cannot show, which is that of a
/// desktop shell, a popup, for want of a parent, and one that starts hidden unless
/// the backend `hides` windows.
pub(crate) fn require_ordinary(
    window: &WindowAttributes,
    hides: bool,
) -> Result<(), PlatformError> {
    let missing = match window.role {
        SurfaceRole::Layer(_) => Capability::LayerShell,
        SurfaceRole::Popup(_) => Capability::Popup,
        _ if !window.visible && !hides => Capability::Hide,
        _ => return Ok(()),
    };
    Err(PlatformError::Unsupported(missing))
}

/// Lets a window that has not opened yet open with `attributes` that `command`
/// changes. Returns whether the command is about how a window opens.
#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
pub(crate) fn opens_so(attributes: &mut WindowAttributes, command: &WindowCommand) -> bool {
    match *command {
        WindowCommand::SetVisible(visible) => attributes.visible = visible,
        WindowCommand::SetSize(size) => attributes.size = size,
        WindowCommand::SetMinSize(size) => attributes.min_size = size,
        WindowCommand::SetMaxSize(size) => attributes.max_size = size,
        WindowCommand::SetFullscreen(fullscreen) => attributes.fullscreen = fullscreen,
        WindowCommand::ToggleMaximize => attributes.maximized = !attributes.maximized,
        WindowCommand::SetResizable(resizable) => attributes.resizable = resizable,
        WindowCommand::MoveTo(output) => attributes.output = Some(output),
        WindowCommand::SetPosition(position) => attributes.position = Some(position),
        WindowCommand::SetLayer(ref layer) if matches!(attributes.role, SurfaceRole::Layer(_)) => {
            attributes.role = SurfaceRole::Layer(layer.clone());
        }
        _ => return false,
    }
    true
}

/// Returns whether an ordinary window with `attributes` has a translucent clear color.
/// It needs an opaque one also as a transparent window, for where nothing shows
/// through.
pub(crate) fn is_translucent(attributes: &WindowAttributes) -> bool {
    !matches!(
        attributes.role,
        SurfaceRole::Layer(_) | SurfaceRole::Popup(_)
    ) && matches!(attributes.clear_color, ColorValue::Literal(color) if !color.is_opaque())
}

/// Returns whether the app holds the lock of the session.
#[cfg(not(target_arch = "wasm32"))]
fn is_locked() -> bool {
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    return lock::holds_run();
    #[cfg(not(all(feature = "wayland", target_os = "linux")))]
    false
}

/// Returns whether `surface` only covers a monitor of the locked session, and is
/// no window of the app's own.
#[cfg(not(target_arch = "wasm32"))]
fn is_cover(surface: SurfaceId) -> bool {
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    return lock::covers(surface);
    #[cfg(not(all(feature = "wayland", target_os = "linux")))]
    {
        let _ = surface;
        false
    }
}

/// Returns the earlier of two instants, if there is one.
pub(crate) fn earliest(one: Option<Instant>, other: Option<Instant>) -> Option<Instant> {
    one.into_iter().chain(other).min()
}

/// What rebuilds an app's root after a hot patch, or says why the patched
/// view must not run.
#[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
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
pub(crate) const FIRST_FRAME_HOLD: Duration = Duration::from_secs(1);

/// The run loop of one app: when its frames run and what they present.
///
/// It never blocks and starts nothing on its own. The window system's event
/// loop owns the thread, hands every [`BackendEvent`] to [`Driver::event`]
/// and every [`PlatformEvent`] to [`Driver::service`], calls
/// [`Driver::turn`] before it sleeps, and stops once [`Driver::closing`].
pub(crate) struct Driver {
    /// The app whose frames the windows run.
    pub(crate) app: App,
    /// The windows that are open, in the order they opened, which are dropped
    /// after the app.
    pub(crate) panes: Vec<Pane>,
    /// The windows the app asked for that the backend has not opened yet.
    #[cfg(not(target_arch = "wasm32"))]
    wanted: VecDeque<Wanted>,
    /// What every window takes over from the options of the run.
    #[cfg(all(
        any(feature = "_window", feature = "embed"),
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    shared: Shared,
    /// The host program that draws the surfaces, when there is one. It hears
    /// what a window system would carry out.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    host: Option<Rc<Host>>,
    /// What the app draws around the windows that nobody else frames.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    client_frame: Option<ClientFrame>,
    /// When closing a window ends the run.
    run_until: RunUntil,
    /// Whether the app has or had a window that shows.
    #[cfg(not(target_arch = "wasm32"))]
    any_shown: bool,
    /// Whether the app hid or showed a window that is open since the backend last
    /// looked.
    #[cfg(all(
        feature = "_window",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) turns: bool,
    /// Follows desktop sheets for the user's app, never for the devtools panel.
    #[cfg(all(
        feature = "_window",
        not(any(target_family = "wasm", target_os = "android"))
    ))]
    desktop_theme: Option<DesktopTheme>,
    /// Whether the watcher of the system's reduced-motion setting runs.
    motion_watcher_started: bool,
    /// What rebuilds the root after a hot patch.
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
    remount: Option<Remount>,
    /// What the services of this crate run later, soonest first.
    deadlines: VecDeque<Deadline>,
    /// How many deadlines were added, which names the next one.
    deadlines_added: u64,
    /// When what waits for a frame runs without one.
    #[cfg(not(target_arch = "wasm32"))]
    late: Option<Instant>,
    /// Since when the only window waits for a frame that it asked for.
    asked: Option<Instant>,
    /// How the last look at the app's windows went.
    #[cfg(not(target_arch = "wasm32"))]
    requests: Requests,
    /// Whether the run is over.
    closing: bool,
    /// Whether the run ends once the lock of the session is over.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    put_off: bool,
    /// The first error that stopped the run.
    error: Option<PlatformError>,
    /// Posts to the event loop from any thread.
    waker: Waker,
}

/// A window the app asked for.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Wanted {
    /// The surface it shows.
    pub(crate) surface: SurfaceId,
    /// The surface whose code asked.
    #[cfg_attr(
        not(any(
            all(feature = "_window", any(target_os = "windows", target_os = "macos")),
            all(any(feature = "wayland", feature = "x11"), target_os = "linux")
        )),
        expect(dead_code, reason = "elsewhere a window cannot be told its parent")
    )]
    pub(crate) parent: SurfaceId,
    /// What it opens with.
    #[cfg_attr(
        not(all(
            any(feature = "_window", feature = "embed"),
            not(target_os = "android")
        )),
        expect(dead_code, reason = "no backend there opens a second window")
    )]
    pub(crate) attributes: Box<WindowAttributes>,
    /// The last command of each kind that no attribute names: the parts that take
    /// clicks, those that blur, the level, and whether a taskbar lists the window.
    #[cfg_attr(
        not(all(
            any(feature = "_window", feature = "embed"),
            not(target_os = "android")
        )),
        expect(dead_code, reason = "no backend there opens a second window")
    )]
    pub(crate) later: [Option<WindowCommand>; 4],
    /// How it follows its content.
    #[cfg(all(
        any(feature = "_window", feature = "embed"),
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    fit: Option<Fit>,
}

/// The options of the run that hold for every window.
#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
struct Shared {
    repaint: RepaintMode,
    show_damage: bool,
    renderer: RendererChoice,
    stats: Option<PresentStatsHandle>,
    on_frame: Option<FrameHook>,
}

/// How long messages, effects and timers wait for a frame before they run
/// without one, because a covered window may not draw for as long as it is
/// covered.
const FRAME_PATIENCE: Duration = Duration::from_millis(100);

/// How many times in a row the driver takes the windows and commands of the app
/// before it lets the event loop go on. An effect that answers each refused
/// window with another one never runs out of them.
#[cfg(not(target_arch = "wasm32"))]
const MAX_REQUEST_ROUNDS: u32 = 32;

/// Whether the app went on asking for windows for as long as the driver
/// listened.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Requests {
    unfinished: bool,
    warned: bool,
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
    /// Creates the app, which knows the monitors `outputs` from the start, and,
    /// when `backend` has a surface already, its presentation path.
    ///
    /// An app that starts without one is laid out at the size its options
    /// ask for until [`BackendEvent::SurfaceCreated`] tells the real one.
    pub(crate) fn open(
        setup: Setup,
        mut backend: Backend,
        waker: Waker,
        outputs: Vec<Output>,
        surface: Option<SurfaceInfo>,
    ) -> Result<Driver, PlatformError> {
        let options = WindowOptions {
            renderer: setup.renderer,
            ..setup.options
        };
        #[cfg(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        let host = match &backend {
            Backend::Embedded(window) => Some(Rc::clone(&window.host)),
            _ => None,
        };
        let (physical, scale, geometry) = placed(surface.as_ref(), &options.window);
        let viewport = match &surface {
            Some(_) => logical_size(physical, scale),
            None => options.window.size,
        };
        #[cfg(target_arch = "wasm32")]
        let shows_through = false;
        #[cfg(not(target_arch = "wasm32"))]
        let shows_through = backend.capabilities().contains(&Capability::Transparency);
        let config = AppConfig {
            viewport,
            scale,
            clear_color: options.window.clears_with(shows_through),
            repaint: options.repaint,
        };
        let mut app = (setup.build)(config, &|app| {
            #[cfg(not(target_arch = "wasm32"))]
            app.set_capabilities(backend.capabilities());
            app.set_window_title(options.window.title.clone());
            app.set_role(&options.window.role);
            app.set_languages(&options.languages);
            app.set_outputs(outputs.clone());
            app.set_window_state(geometry);
            if let Some(surface) = &surface {
                app.set_output(surface.output);
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            app.set_system_locale(crate::locale::system());
            #[cfg(not(target_arch = "wasm32"))]
            backend.prepare(app);
        });
        #[cfg(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        if let Backend::Embedded(window) = &mut backend {
            window.open_first(app.root_surface(), &options.window);
        }
        #[cfg(all(
            feature = "_window",
            not(any(target_family = "wasm", target_os = "android"))
        ))]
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
        #[cfg(all(feature = "_window", not(target_os = "android")))]
        backend.lend_handles(app.root_surface());
        app.set_clipboard(backend.clipboard());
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
        #[cfg(all(
            feature = "_window",
            not(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))
        ))]
        crate::instance::follow(&waker);

        #[cfg(all(
            any(feature = "_window", feature = "embed"),
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        let shared = Shared {
            repaint: options.repaint,
            show_damage: options.show_damage,
            renderer: options.renderer,
            stats: options.stats.clone(),
            on_frame: options.on_frame.clone(),
        };
        let run_until = options.run_until;
        #[cfg(all(feature = "wayland", target_os = "linux"))]
        let client_frame = options.client_frame.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let any_shown = options.window.visible;
        let pane = Pane::new(
            app.root_surface(),
            &mut app,
            backend,
            options,
            setup.script,
            (physical, scale, geometry),
            #[cfg(feature = "_devtools")]
            surface.is_some(),
        );
        let mut driver = Driver {
            app,
            panes: vec![pane],
            #[cfg(not(target_arch = "wasm32"))]
            wanted: VecDeque::new(),
            #[cfg(all(
                any(feature = "_window", feature = "embed"),
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            shared,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            host,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            client_frame,
            run_until,
            #[cfg(not(target_arch = "wasm32"))]
            any_shown,
            #[cfg(all(
                feature = "_window",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            turns: false,
            #[cfg(all(
                feature = "_window",
                not(any(target_family = "wasm", target_os = "android"))
            ))]
            desktop_theme,
            motion_watcher_started,
            #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
            remount: setup.remount,
            deadlines: VecDeque::new(),
            deadlines_added: 0,
            #[cfg(not(target_arch = "wasm32"))]
            late: None,
            asked: None,
            #[cfg(not(target_arch = "wasm32"))]
            requests: Requests::default(),
            closing: false,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            put_off: false,
            error: None,
            waker,
        };
        if let Some(surface) = surface {
            let Driver { app, panes, .. } = &mut driver;
            match panes[0].presenter(app.surface_size()) {
                Ok(presenter) => panes[0].attach(app, surface, presenter),
                #[cfg(not(target_arch = "wasm32"))]
                Err(error) if is_locked() => driver.broke(driver.root(), error),
                Err(error) => return Err(error),
            }
        }
        driver.run_requests();
        #[cfg(all(
            any(feature = "_window", feature = "embed"),
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        driver.on(driver.root(), Pane::fit_content);
        Ok(driver)
    }

    /// Draws the app's frame around the content of `surface` if it is `framed`, and
    /// takes the frame away otherwise. Returns whether that changes what the window
    /// shows, which it then draws.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    pub(crate) fn set_framed(&mut self, surface: SurfaceId, framed: bool) -> bool {
        let frame = self.client_frame.clone().filter(|_| framed);
        let app = self.app.surface_mut(surface);
        let changes = app.is_some_and(|mut app| app.set_window_frame(frame));
        if changes && let Some(pane) = self.pane(surface) {
            pane.request_redraw();
        }
        changes
    }

    /// Returns the name of the first window's surface.
    pub(crate) fn root(&self) -> SurfaceId {
        self.app.root_surface()
    }

    /// Returns the window that shows `surface`, while it is open.
    pub(crate) fn pane(&mut self, surface: SurfaceId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|pane| pane.id == surface)
    }

    /// Runs `act` with the window that shows `surface` and with the app,
    /// which acts on that surface meanwhile. Does nothing once it closed.
    pub(crate) fn on<R>(
        &mut self,
        surface: SurfaceId,
        act: impl FnOnce(&mut Pane, &mut App) -> R,
    ) -> Option<R> {
        let pane = self.panes.iter_mut().find(|pane| pane.id == surface)?;
        let mut app = self.app.surface_mut(surface)?;
        Some(act(pane, &mut app))
    }

    /// Runs `act` with every open window, as [`Driver::on`] does.
    pub(crate) fn each(&mut self, mut act: impl FnMut(&mut Pane, &mut App)) {
        for pane in &mut self.panes {
            if let Some(mut app) = self.app.surface_mut(pane.id) {
                act(pane, &mut app);
            }
        }
    }

    /// Handles one event of the window that shows `surface`, and
    /// [settles](Driver::settle).
    pub(crate) fn event(&mut self, surface: SurfaceId, event: BackendEvent) {
        let result = match event {
            BackendEvent::Redraw(refreshed) => self.redraw(surface, refreshed),
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            BackendEvent::ColorScheme(scheme) => {
                self.app.set_system_color_scheme(Some(scheme));
                #[cfg(target_arch = "wasm32")]
                self.app.set_system_accent(web_appearance::accent());
                self.redraw_if_needed();
                Ok(())
            }
            BackendEvent::LongPressTime(time) => {
                self.app.set_long_press_time(time);
                Ok(())
            }
            BackendEvent::Input(mut inputs) => {
                if inputs
                    .iter()
                    .any(|input| matches!(input, InputEvent::WindowFocus(true)))
                {
                    self.returned_to(surface);
                }
                self.on(surface, |pane, app| {
                    for input in inputs.drain(..) {
                        pane.input(app, input);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    pane.backend.input_done();
                    pane.spare_inputs = inputs;
                    pane.update_ime(app, false);
                });
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            BackendEvent::Insets {
                safe_area,
                keyboard,
            } => {
                self.on(surface, |pane, app| {
                    app.set_insets(safe_area, keyboard);
                    pane.redraw_if_needed(app);
                });
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            BackendEvent::TextScale(scale) => {
                self.app.set_text_scale(scale);
                self.redraw_if_needed();
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            BackendEvent::BackProgress(progress) => {
                self.on(surface, |_, app| app.set_back_progress(progress));
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            BackendEvent::Back => {
                self.on(surface, |_, app| app.go_back());
                Ok(())
            }
            BackendEvent::Closed => {
                self.close(surface);
                Ok(())
            }
            BackendEvent::ConnectionLost(error) => {
                self.fail(error);
                #[cfg(not(target_arch = "wasm32"))]
                self.app
                    .end_surfaces(SurfaceState::Failed(SurfaceError::Disconnected));
                return;
            }
            event => {
                let moves = matches!(
                    event,
                    BackendEvent::SurfaceCreated(_)
                        | BackendEvent::SurfaceLost
                        | BackendEvent::Paused(_)
                );
                if matches!(event, BackendEvent::SurfaceLost) {
                    self.asked = None;
                }
                let result = self.on(surface, |pane, app| pane.surface_event(app, event));
                if moves {
                    self.update_activity();
                }
                result.unwrap_or(Ok(()))
            }
        };
        if let Err(error) = result {
            self.broke(surface, error);
        }
        self.settle(surface);
    }

    /// Takes `error`, after which `surface` cannot be drawn anymore. The run
    /// [stops](Driver::stop) when it is the first window, and goes on without any
    /// other.
    fn broke(&mut self, surface: SurfaceId, error: PlatformError) {
        #[cfg(not(target_arch = "wasm32"))]
        if surface != self.root() || !self.stop() {
            warn(&format!("a window closed because it broke: {error}"));
            self.on(surface, |pane, app| pane.detach(app));
            self.end(surface, SurfaceState::Failed(SurfaceError::Lost));
            if surface == self.root() {
                self.error.get_or_insert(error);
            }
            return;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = surface;
        self.fail(error);
    }

    /// Runs one frame of `surface`, and ends the run after the last one it
    /// may present. The frame counts as the one at `refreshed`, or at the
    /// moment.
    fn redraw(
        &mut self,
        surface: SurfaceId,
        refreshed: Option<Instant>,
    ) -> Result<(), PlatformError> {
        self.redraw_with(surface, |pane, app| pane.redraw(app, refreshed))
    }

    /// Runs one frame of `surface` with `draw`, as [`Driver::redraw`] does.
    fn redraw_with(
        &mut self,
        surface: SurfaceId,
        draw: impl FnOnce(&mut Pane, &mut App) -> Result<Option<Drawn>, PlatformError>,
    ) -> Result<(), PlatformError> {
        let closing = self.closing;
        if self.pane(surface).is_some_and(|pane| pane.draws(closing)) {
            self.watch_motion();
            let drawn = self.on(surface, draw).transpose()?;
            #[cfg(any(
                all(
                    feature = "embed",
                    not(any(target_arch = "wasm32", target_os = "android"))
                ),
                all(feature = "x11", target_os = "linux"),
                all(
                    feature = "wayland",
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
            self.show_drag_preview(surface);
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.late = None;
            }
            self.asked = None;
            if let Some(drawn) = drawn.flatten() {
                self.watch_motion();
                self.on(surface, |pane, app| pane.schedule(app, &drawn));
            } else {
                self.update_activity();
            }
        }
        if self.pane(surface).is_some_and(|pane| pane.finished()) {
            self.stop();
        }
        Ok(())
    }

    /// Runs one frame of `surface`, which `present` draws, and
    /// [settles](Driver::settle).
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn render(
        &mut self,
        surface: SurfaceId,
        present: impl FnOnce(&mut Presenter, &FrameOutput<'_>) -> Attempt<(PresentedFrame, Duration)>,
    ) {
        let drawn = self.redraw_with(surface, |pane, app| {
            pane.redraw_with(app, None, |presenter, frame, _, _| {
                Ok(present(presenter, frame))
            })
        });
        if let Err(error) = drawn {
            self.broke(surface, error);
        }
        self.settle(surface);
    }

    /// Returns the open surfaces, and those the app asked for.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn surfaces(&self) -> impl Iterator<Item = SurfaceId> + '_ {
        let wanted = self.wanted.iter().map(|wanted| wanted.surface);
        self.panes.iter().map(|pane| pane.id).chain(wanted)
    }

    /// Returns whether the app has work that nobody ran yet, such as the
    /// effects of a signal the host wrote.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn waits(&self) -> bool {
        !self.requests.unfinished && (self.app.has_waiting_work() || self.app.has_window_requests())
    }

    /// Returns what the host of `surface` knows of it, once it has a pane.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn embedded(&mut self, surface: SurfaceId) -> Option<&mut EmbeddedWindow> {
        match &mut self.pane(surface)?.backend {
            Backend::Embedded(window) => Some(window),
            _ => None,
        }
    }

    /// Ends every hold the user has on `surface`, which is about to lose its
    /// pixels.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn let_go(&mut self, surface: SurfaceId) {
        self.on(surface, Pane::let_go);
    }

    /// Returns the accessibility update that the owner of `surface` is due,
    /// which is the whole tree when it wants it `anew`.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn take_a11y_update(
        &mut self,
        surface: SurfaceId,
        anew: bool,
    ) -> Option<accesskit::TreeUpdate> {
        self.on(surface, |pane, app| pane.take_a11y_update(app, anew))?
    }

    /// Leaves out what does not show from the accessibility tree of `surface`.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn leave_out_hidden(&mut self, surface: SurfaceId) {
        self.on(surface, |pane, _| pane.a11y.leave_out_hidden());
    }

    /// Returns the widget whose text has the link `id` on `surface`.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn a11y_link(
        &mut self,
        surface: SurfaceId,
        id: accesskit::NodeId,
    ) -> Option<smudge_core::tree::WidgetId> {
        self.on(surface, |pane, _| pane.a11y.link_target(id))?
            .map(|(owner, _)| owner)
    }

    /// Carries out `request` of an assistive tool on `surface`, and returns
    /// whether the app did what it asks for.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) fn a11y_action(
        &mut self,
        surface: SurfaceId,
        request: accesskit::ActionRequest,
    ) -> bool {
        let done = self.on(surface, |pane, app| pane.run_a11y_action(app, request));
        self.settle(surface);
        done.unwrap_or(false)
    }

    /// Tells the app where it stands, which its effects hear at once. It is
    /// active as long as one of its windows is, and stopped once all of them
    /// are.
    ///
    /// What moves in a window stands still with the app and not with the
    /// window, because all animations share one time.
    fn update_activity(&mut self) {
        let any = |activity| self.panes.iter().any(|pane| pane.activity() == activity);
        let activity = if any(Activity::Active) {
            Activity::Active
        } else if any(Activity::Paused) {
            Activity::Paused
        } else if any(Activity::Stopped) {
            Activity::Stopped
        } else {
            return;
        };
        self.app.set_activity(activity);
        let still = activity != Activity::Active;
        self.each(|pane, app| {
            if std::mem::replace(&mut pane.still, still) != still && pane.driven(app) {
                pane.request_redraw();
            }
        });
    }

    /// Returns whether no window shows the app and the app stops for that.
    fn is_stopped(&self) -> bool {
        !self.panes.is_empty() && self.panes.iter().all(Pane::is_stopped)
    }

    /// Starts following the system's reduced-motion setting once the app has
    /// a use for it, which is before the first motion of a transition that
    /// the last frame mounted.
    fn watch_motion(&mut self) {
        if !self.motion_watcher_started
            && self.app.wants_system_reduced_motion()
            && let Some(pane) = self.panes.first_mut()
        {
            self.motion_watcher_started = true;
            pane.backend
                .watch_reduced_motion(&mut self.app, &self.waker);
        }
    }

    /// Returns whether something in the first window takes the system's back
    /// action.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn takes_back(&self) -> bool {
        !self.closing && self.app.takes_back()
    }

    /// Carries out what the app asked for and shows the cursor `surface` asks
    /// for, which follows every event of the window system, one that never
    /// reached the driver included.
    ///
    /// The window system honors an interactive move or resize only during
    /// the press that started it, and a close must end the loop before the
    /// next event reaches the app.
    pub(crate) fn settle(&mut self, surface: SurfaceId) {
        self.run_requests();
        #[cfg(all(
            any(feature = "_window", feature = "embed"),
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        self.on(surface, Pane::fit_content);
        self.on(surface, Pane::apply_look);
    }

    /// Takes the windows the app asked for and runs the commands it queued,
    /// until neither is left. Only then does the run end for want of a window,
    /// once the effects that may still ask for one have run.
    ///
    /// What is left after [`MAX_REQUEST_ROUNDS`] waits for the next turn.
    pub(crate) fn run_requests(&mut self) {
        #[cfg(target_arch = "wasm32")]
        self.obey();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.requests.unfinished = false;
            for _ in 0..MAX_REQUEST_ROUNDS {
                if self.closing {
                    return;
                }
                let followed = self.follow_windows();
                if self.obey() || followed {
                    continue;
                }
                let ends = self.run_until == RunUntil::LastWindowCloses
                    && self.any_shown
                    && self
                        .panes
                        .iter()
                        .all(|pane| pane.unseen || is_cover(pane.id))
                    && self.wanted.iter().all(|wanted| is_cover(wanted.surface));
                if !ends {
                    return;
                }
                let last = !self.app.has_waiting_work();
                self.app.run_waiting_work();
                if last && !self.stop() {
                    return;
                }
            }
            self.requests.unfinished = !self.closing;
            if !self.closing && !std::mem::replace(&mut self.requests.warned, true) {
                warn("the app keeps asking for windows in answer to what became of the last");
            }
        }
    }

    /// Runs the window commands the app queued, and returns whether there
    /// were any. A window that has not opened yet opens as the commands say.
    fn obey(&mut self) -> bool {
        let commands = self.app.take_window_commands();
        let any = !commands.is_empty();
        for (surface, command) in commands {
            match command {
                // Ending the loop on the web would tear down the page's input
                // handling, and a page cannot close itself.
                WindowCommand::Close | WindowCommand::Quit if cfg!(target_arch = "wasm32") => {}
                #[cfg(not(target_arch = "wasm32"))]
                _ if is_cover(surface) && !matches!(command, WindowCommand::Quit) => {}
                #[cfg(all(
                    feature = "embed",
                    not(any(target_arch = "wasm32", target_os = "android"))
                ))]
                WindowCommand::Close
                    if let Some(host) = &self.host
                        && host.own.borrow().contains(&surface) =>
                {
                    host.push(HostRequest::Window(surface, command));
                }
                WindowCommand::Close => self.close(surface),
                #[cfg(all(
                    feature = "embed",
                    not(any(target_arch = "wasm32", target_os = "android"))
                ))]
                WindowCommand::Quit if let Some(host) = &self.host => {
                    host.push(HostRequest::Window(surface, command));
                }
                WindowCommand::Quit => {
                    self.stop();
                }
                #[cfg(all(
                    any(feature = "_window", feature = "embed"),
                    not(any(target_arch = "wasm32", target_os = "android"))
                ))]
                command
                    if let Some(at) = self
                        .wanted
                        .iter()
                        .position(|wanted| wanted.surface == surface) =>
                {
                    let kind = match command {
                        WindowCommand::SetInputRegion(_) => Some(0),
                        WindowCommand::SetBackgroundBlur(_) => Some(1),
                        WindowCommand::SetLevel(_) => Some(2),
                        WindowCommand::SetTaskbar(_) => Some(3),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        self.wanted[at].later[kind] = Some(command);
                        continue;
                    }
                    if matches!(command, WindowCommand::SetSize(_)) {
                        self.wanted[at].fit = None;
                    }
                    if !opens_so(&mut self.wanted[at].attributes, &command) {
                        continue;
                    }
                    #[cfg(feature = "embed")]
                    if let Some(host) = &self.host {
                        host.push(HostRequest::Window(surface, command));
                    }
                }
                command => {
                    #[cfg(all(
                        feature = "_window",
                        not(any(target_arch = "wasm32", target_os = "android"))
                    ))]
                    {
                        self.turns |= matches!(command, WindowCommand::SetVisible(_));
                    }
                    self.on(surface, |pane, app| {
                        #[cfg(all(
                            any(feature = "_window", feature = "embed"),
                            not(any(target_arch = "wasm32", target_os = "android"))
                        ))]
                        if matches!(command, WindowCommand::SetSize(_)) {
                            pane.fit = None;
                        }
                        pane.apply_command(app, command);
                    });
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        let mut panes = self.panes.iter();
                        self.any_shown |= panes.any(|pane| !pane.unseen && !is_cover(pane.id));
                    }
                }
            }
        }
        any
    }

    /// Ends the run, unless the app holds the lock of the session. Nobody could
    /// unlock that anymore, so the run ends once the lock is over. Returns whether
    /// it ends now.
    fn stop(&mut self) -> bool {
        #[cfg(all(feature = "wayland", target_os = "linux"))]
        if is_locked() {
            let before = std::mem::replace(&mut self.put_off, true);
            if !before && lock::state() != LockState::Unlocking {
                warn("the app goes on until it unlocks the session, which nobody else could do");
            }
            return false;
        }
        self.closing = true;
        true
    }

    /// Ends the run now if a lock of the session kept it from that and none does
    /// anymore. The app can ask for another one in answer to the end of the last, so
    /// its effects run first.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    pub(crate) fn release(&mut self) {
        self.app.run_waiting_work();
        if !is_locked() {
            self.closing |= std::mem::take(&mut self.put_off);
        }
        self.run_requests();
    }

    /// Closes the window that shows `surface`, and ends the run when that is
    /// the first one and the run lasts as long. One that is gone already stays
    /// as it is. A link that the closing window asked for still opens.
    fn close(&mut self, surface: SurfaceId) {
        if surface == self.root() && self.run_until == RunUntil::FirstWindowCloses && self.stop() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.on(surface, |pane, app| {
                pane.apply_requests(app);
                pane.detach(app);
                app.set_output(None);
            });
            self.end(surface, SurfaceState::Closed);
        }
    }

    /// Ends the life of `surface` in `state`: its cleanup runs, and then its
    /// window goes.
    #[cfg(not(target_arch = "wasm32"))]
    fn end(&mut self, surface: SurfaceId, state: SurfaceState) {
        #[cfg(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        if let Some(host) = &self.host
            && (self.wanted.iter().any(|wanted| wanted.surface == surface)
                || self.panes.iter().any(|pane| pane.id == surface))
        {
            host.end(surface);
        }
        self.app.set_surface_state(surface, state);
        self.wanted.retain(|wanted| wanted.surface != surface);
        let open = self.panes.len();
        self.panes.retain(|pane| pane.id != surface);
        self.asked = None;
        #[cfg(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        if self.host.is_some() && surface == self.root() {
            self.app.remount(panel);
        }
        if self.panes.len() < open {
            self.update_activity();
        }
    }

    /// Notes the windows the app asked for, and closes those whose surface
    /// is gone. Returns whether there were any.
    ///
    /// An ordinary window with a translucent clear color is refused before the window
    /// system hears of it, as the first window is.
    #[cfg(not(target_arch = "wasm32"))]
    fn follow_windows(&mut self) -> bool {
        let changes = self.app.take_window_changes();
        let any = !changes.is_empty();
        for change in changes {
            match change {
                WindowChange::Open {
                    surface,
                    attributes,
                    ..
                } if is_translucent(&attributes) && !self.is_embedded() => {
                    self.refuse(surface, SurfaceError::Refused, &PlatformError::ClearColor);
                }
                WindowChange::Open {
                    surface,
                    parent,
                    #[cfg_attr(
                        any(
                            target_os = "android",
                            not(any(feature = "_window", feature = "embed"))
                        ),
                        expect(unused_mut, reason = "no backend there opens a second window")
                    )]
                    mut attributes,
                } => {
                    #[cfg(all(
                        any(feature = "_window", feature = "embed"),
                        not(any(target_arch = "wasm32", target_os = "android"))
                    ))]
                    let fit = Fit::new(&attributes).and_then(|mut fit| {
                        let mut app = self.app.surface_mut(surface)?;
                        attributes.size = fit.ask(&mut app)?;
                        Some(fit)
                    });
                    #[cfg(all(
                        feature = "embed",
                        not(any(target_arch = "wasm32", target_os = "android"))
                    ))]
                    if let Some(host) = &self.host {
                        host.push(HostRequest::OpenSurface {
                            surface,
                            parent: Some(parent),
                            attributes: attributes.clone(),
                        });
                    }
                    self.wanted.push_back(Wanted {
                        surface,
                        parent,
                        attributes,
                        later: [const { None }; 4],
                        #[cfg(all(
                            any(feature = "_window", feature = "embed"),
                            not(any(target_arch = "wasm32", target_os = "android"))
                        ))]
                        fit,
                    });
                }
                WindowChange::Closed(surface) => self.end(surface, SurfaceState::Closed),
                _ => {}
            }
        }
        any
    }

    /// Takes the next window the app asked for. The backend opens it and
    /// answers with [`Driver::opened`] or [`Driver::refused`].
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_wanted(&mut self) -> Option<Wanted> {
        if self.closing {
            return None;
        }
        self.wanted.pop_front()
    }

    /// Returns the next window the app asked for that `waits` does not hold back.
    #[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
    pub(crate) fn next_wanted(&self, waits: impl Fn(&Wanted) -> bool) -> Option<&Wanted> {
        let mut wanted = self.wanted.iter().filter(|_| !self.closing);
        wanted.find(|wanted| !waits(wanted))
    }

    /// Returns what the window that shows `surface` opens with, as long as the
    /// app wants it and it has not opened yet.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    pub(crate) fn wanted_attributes(&self, surface: SurfaceId) -> Option<&WindowAttributes> {
        let mut wanted = self.wanted.iter();
        let found = wanted.find(|wanted| wanted.surface == surface)?;
        Some(&found.attributes)
    }

    /// Takes the window the app asked for that shows `surface`, as
    /// [`Driver::take_wanted`] takes the next one.
    #[cfg(any(
        all(any(feature = "wayland", feature = "x11"), target_os = "linux"),
        all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        )
    ))]
    pub(crate) fn take_wanted_for(&mut self, surface: SurfaceId) -> Option<Wanted> {
        let mut wanted = self.wanted.iter();
        let at = wanted.position(|wanted| wanted.surface == surface)?;
        self.wanted.remove(at)
    }

    /// Returns `surface` while it waits for the host to show it.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn wanted(&mut self, surface: SurfaceId) -> Option<&mut Wanted> {
        self.wanted
            .iter_mut()
            .find(|wanted| wanted.surface == surface)
    }

    /// Returns whether a host program draws the surfaces.
    #[cfg(not(target_arch = "wasm32"))]
    fn is_embedded(&self) -> bool {
        #[cfg(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        ))]
        return self.host.is_some();
        #[cfg(not(all(
            feature = "embed",
            not(any(target_arch = "wasm32", target_os = "android"))
        )))]
        false
    }

    /// Tells the app the monitors, and each window the one it is on.
    #[cfg(all(
        feature = "_window",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn follow_outputs(
        &mut self,
        outputs: Vec<Output>,
        shown_on: impl Fn(&Pane) -> Option<OutputId>,
    ) {
        self.app.set_outputs(outputs);
        self.each(|pane, app| app.set_output(shown_on(pane)));
    }

    /// Takes the window the backend opened for `wanted`, and shows its
    /// surface in it. One that stays hidden has no `info`.
    #[cfg(all(
        any(feature = "_window", feature = "embed"),
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn opened(&mut self, wanted: Wanted, backend: Backend, info: Option<SurfaceInfo>) {
        let surface = wanted.surface;
        let options = WindowOptions {
            window: *wanted.attributes,
            repaint: self.shared.repaint,
            show_damage: self.shared.show_damage,
            renderer: self.shared.renderer,
            stats: self.shared.stats.clone(),
            on_frame: self.shared.on_frame.clone(),
            ..WindowOptions::default()
        };
        let shown = self.app.surface_mut(surface).map(|mut app| {
            #[cfg(feature = "_window")]
            backend.lend_handles(surface);
            let placed = placed(info.as_ref(), &options.window);
            app.set_window_state(placed.2);
            if let Some(output) = info.as_ref().and_then(|info| info.output) {
                app.set_output(Some(output));
            }
            let mut pane = Pane::new(
                surface,
                &mut app,
                backend,
                options,
                None,
                placed,
                #[cfg(feature = "_devtools")]
                info.is_some(),
            );
            pane.fit = wanted.fit;
            if let Some(info) = info {
                pane.surface_event(&mut app, BackendEvent::SurfaceCreated(info))?;
            }
            for command in wanted.later.into_iter().flatten() {
                pane.apply_command(&mut app, command);
            }
            Ok::<Pane, PlatformError>(pane)
        });
        match shown {
            Some(Ok(pane)) => {
                self.any_shown |= !pane.unseen && !is_cover(surface);
                self.panes.push(pane);
                self.update_activity();
                self.app.set_surface_state(surface, SurfaceState::Open);
            }
            Some(Err(error)) => self.refuse(surface, SurfaceError::Refused, &error),
            None => {}
        }
        self.settle(surface);
    }

    /// Takes the window system's refusal to show `surface`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refused(
        &mut self,
        surface: SurfaceId,
        why: SurfaceError,
        reason: &dyn std::fmt::Display,
    ) {
        self.refuse(surface, why, reason);
        self.run_requests();
    }

    /// Fails `surface`, whose window cannot open, and logs the `reason`.
    #[cfg(not(target_arch = "wasm32"))]
    fn refuse(&mut self, surface: SurfaceId, why: SurfaceError, reason: &dyn std::fmt::Display) {
        warn(&format!("a window did not open: {reason}"));
        self.end(surface, SurfaceState::Failed(why));
    }

    /// Handles what a service of this crate posted through the [`Waker`].
    ///
    /// With one window its next frame delivers the messages of other threads.
    /// With several they are delivered here, so that only the windows they
    /// change draw.
    pub(crate) fn service(&mut self, event: PlatformEvent) {
        match event {
            #[cfg(all(feature = "_window", target_os = "linux"))]
            PlatformEvent::DesktopThemeChanged => {
                if let Some(theme) = &mut self.desktop_theme
                    && theme.reload(&mut self.app)
                {
                    self.request_redraws();
                }
            }
            #[cfg(all(
                feature = "_window",
                not(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))
            ))]
            PlatformEvent::Activation(start, answer) => {
                if self.app.activate(start)
                    && let Some(answer) = answer
                {
                    let _ = answer.try_send(());
                }
                self.redraw_if_needed();
                self.run_requests();
            }
            PlatformEvent::Wake => {
                if self.panes.len() != 1 {
                    self.app.deliver_messages();
                }
                self.each(|pane, app| {
                    if app.needs_frame() {
                        pane.request_redraw();
                    }
                });
            }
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
            PlatformEvent::WaylandDataDevice => {}
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            PlatformEvent::A11y(readers, generation, event) => {
                let mut panes = self.panes.iter();
                let read = panes.find(|pane| Arc::ptr_eq(&pane.reader_generation, &readers));
                if let Some(surface) = read.map(|pane| pane.id) {
                    self.on(surface, |pane, app| {
                        pane.handle_a11y_event(app, generation, event);
                    });
                }
            }
            #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
            PlatformEvent::HotPatch(patch) => self.hot_patch(patch),
            #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
            PlatformEvent::HotBuild(build) => self.hot_build(build),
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
            PlatformEvent::AppearanceChanged(report) => {
                apply_appearance(&mut self.app, report);
                self.each(|pane, app| {
                    if pane.first_frame_hold.is_some() {
                        pane.end_first_frame_hold();
                    } else {
                        pane.redraw_if_needed(app);
                    }
                });
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::RefreshAccent => {
                self.app.set_system_accent(web_appearance::accent());
                self.redraw_if_needed();
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::LanguagesChanged => {
                self.app.set_system_locale(crate::locale::system());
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
        self.go_round(true)
    }

    /// Does what [`Driver::turn`] does, and returns as well whether code of the
    /// app may have run with it.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    pub(crate) fn turn_watched(&mut self) -> (Option<Instant>, bool) {
        let panes = self.panes.len();
        let due = earliest(self.next_deadline(), self.await_late_work());
        let due = earliest(due, self.app.next_task_step());
        let until = self.turn();
        let ran = due.is_some_and(|due| due <= self.app.now()) || panes != self.panes.len();
        (until, ran)
    }

    /// Does what [`Driver::turn`] does, but leaves the timers that are due to
    /// the next turn, for which the returned instant has come then.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn catch_up(&mut self) -> Option<Instant> {
        self.go_round(false)
    }

    fn go_round(&mut self, runs_timers: bool) -> Option<Instant> {
        self.run_due_deadlines();
        if !self.panes.iter().any(Pane::is_shown) {
            self.app.run_waiting_work();
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.run_late_work();
        if runs_timers {
            self.run_tasks();
        }
        let wait = self.wait(runs_timers);
        self.run_requests();
        self.each(|pane, app| {
            pane.apply_look(app);
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            pane.update_a11y(app, pane.app_woke.get(), true);
        });
        let deadline = self.deadlines.front().map(|deadline| deadline.at);
        #[cfg(not(target_arch = "wasm32"))]
        let deadline = earliest(deadline, self.await_late_work());
        let tasks = match self.stands_still() {
            true => None,
            false => self.app.next_task_step(),
        };
        earliest(earliest(wait, deadline), tasks)
    }

    /// Polls the tasks of the app that are ready, whether or not a window shows
    /// it, unless nothing of it runs now.
    pub(crate) fn run_tasks(&mut self) {
        if !self.stands_still() && self.app.run_tasks() {
            self.redraw_if_needed();
        }
    }

    /// Runs the messages and effects that waited too long for a frame.
    #[cfg(not(target_arch = "wasm32"))]
    fn run_late_work(&mut self) {
        let now = self.app.now();
        if self.await_late_work().is_some_and(|at| at <= now) {
            self.app.run_waiting_work();
            self.redraw_if_needed();
            self.late = self.app.has_waiting_work().then_some(now + DEFAULT_PERIOD);
        }
    }

    /// Returns when the messages and effects that wait for a frame run without
    /// one, or when to look at the app's windows again if they were too many.
    ///
    /// While the first window, whose redraws they ask for, is not shown, that
    /// is at once. While a first frame is held nothing of the app runs.
    #[cfg(not(target_arch = "wasm32"))]
    fn await_late_work(&mut self) -> Option<Instant> {
        if self.requests.unfinished {
            self.late = Some(self.app.now() + DEFAULT_PERIOD);
            return self.late;
        }
        if !self.app.has_waiting_work() || self.stands_still() {
            self.late = None;
            return None;
        }
        let now = self.app.now();
        let root = self.root();
        let mut panes = self.panes.iter();
        let at = if panes.any(|pane| pane.id == root && pane.is_shown()) {
            self.late.unwrap_or(now + FRAME_PATIENCE)
        } else {
            self.late.unwrap_or(now)
        };
        self.late = Some(at);
        self.late
    }

    /// Returns whether the app waits for its first frame or for a window of
    /// another crate, and nothing of it runs meanwhile.
    fn stands_still(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.panes.iter().any(Pane::is_held) {
            return true;
        }
        self.is_stopped()
    }

    /// Runs the timers that are due, if `runs_timers`, and returns when the next
    /// one is, or when a window starts its next frame, whichever comes first.
    ///
    /// While the first frame is held for the desktop's color scheme, nothing
    /// of the app runs: a paced app would sleep past the end of the hold, and
    /// a timer due at once would ask for a redraw the hold answers with
    /// nothing.
    ///
    /// A window that draws frame after frame runs the timers in its frames, until
    /// one does not come for [`FRAME_PATIENCE`], as while the window is covered.
    /// If its next frame is further away than the display's, they run before it.
    /// With several windows they run here as well, because the one that draws
    /// may be covered, and then its frames can stand still. The same holds for
    /// one window whose backend tells that the window system holds its frames
    /// back.
    ///
    /// An app with nothing that draws runs its due timers between frames: one
    /// that writes a signal wakes a window through the app's wake callback,
    /// and one that changes nothing draws no frame, so it never costs a
    /// present. A timer that is due again at once, such as one a callback just
    /// scheduled with no delay, asks for a frame, which runs it.
    ///
    /// Without a surface there are no frames, so a tick, an event hook and a
    /// spring stand still. The timers go on, and one that is due again at
    /// once waits for the time a frame would take. On a window from another
    /// crate they wait for the next surface, and what came due by then runs
    /// before its first frame.
    fn wait(&mut self, runs_timers: bool) -> Option<Instant> {
        let (mut held, mut driven) = (false, false);
        let mut soonest = None;
        self.each(|pane, app| {
            let (pace, at) = pane.pace(app);
            held |= pace == Pace::Held;
            driven |= pace == Pace::Driven;
            soonest = earliest(soonest, at);
        });
        if held || self.is_stopped() {
            return soonest;
        }
        let alone = matches!(&self.panes[..], [pane] if !pane.backend.is_blocked())
            && !self.misses_a_frame();
        if driven && alone {
            let Some(next) = soonest else {
                return self.await_frame();
            };
            let period = self.panes[0].pacing.frame_period;
            if next <= self.app.now() + period.unwrap_or(DEFAULT_PERIOD) {
                return soonest;
            }
        }
        if !runs_timers {
            return earliest(soonest, self.next_deadline());
        }
        if wait_decision(self.next_deadline(), self.app.now()) == WaitDecision::Now {
            self.run_timers();
        }
        let now = self.app.now();
        let next = match wait_decision(self.next_deadline(), now) {
            WaitDecision::Now if alone && !driven && self.panes.iter().all(Pane::is_shown) => {
                self.request_redraws();
                return self.await_frame();
            }
            WaitDecision::Now => Some(now + DEFAULT_PERIOD),
            WaitDecision::Until(deadline) => Some(deadline),
            WaitDecision::Wait => None,
        };
        earliest(soonest, next)
    }

    /// Runs the timers that are due, those of a devtools overlay as well.
    pub(crate) fn run_timers(&mut self) {
        self.app.run_due_timers();
        self.each(|pane, app| {
            pane.run_overlay_timers();
            pane.redraw_if_needed(app);
        });
    }

    /// Notes that the only window waits for a frame, and returns when a timer
    /// runs without it.
    fn await_frame(&mut self) -> Option<Instant> {
        let at = *self.asked.get_or_insert(self.app.now()) + FRAME_PATIENCE;
        self.next_deadline().map(|deadline| deadline.max(at))
    }

    /// Returns whether the frame that the only window waits for is overdue.
    fn misses_a_frame(&self) -> bool {
        let overdue = |since| since + FRAME_PATIENCE <= self.app.now();
        self.asked.is_some_and(overdue)
    }

    /// Returns the soonest deadline of the app's timers, or of a devtools
    /// overlay's while it shows.
    fn next_deadline(&self) -> Option<Instant> {
        let overlays = self.panes.iter().filter_map(Pane::overlay_deadline).min();
        earliest(self.app.next_deadline(), overlays)
    }

    /// Runs `on_due` with the app once `at` has passed, between two frames and
    /// whether or not a window has a surface. It runs outside every surface,
    /// so it owns nothing and belongs to no window.
    ///
    /// Deadlines that are due together run in the order of their instants.
    #[cfg_attr(
        not(all(test, feature = "_window")),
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
        not(all(test, feature = "_window")),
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
            (deadline.on_due)(&mut self.app);
            ran = true;
        }
        if ran {
            self.redraw_if_needed();
        }
    }

    /// Returns the surface with a widget that holds the pointer lock and wants
    /// raw motion.
    #[cfg(all(
        feature = "_window",
        not(any(target_os = "android", target_os = "linux"))
    ))]
    pub(crate) fn pointer_lock(&self) -> Option<SurfaceId> {
        let mut panes = self.panes.iter();
        panes.find(|pane| pane.pointer_locked).map(|pane| pane.id)
    }

    /// Asks for a frame of every window.
    pub(crate) fn request_redraws(&self) {
        for pane in &self.panes {
            pane.request_redraw();
        }
    }

    /// Asks for a frame of the first window, whose frames run the app's tick.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn redraw_root(&mut self) {
        let root = self.root();
        if let Some(pane) = self.pane(root) {
            pane.request_redraw();
        }
    }

    /// Asks for a frame of each window whose surface or devtools have work
    /// for one.
    pub(crate) fn redraw_if_needed(&mut self) {
        self.each(|pane, app| pane.redraw_if_needed(app));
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

    /// Catches up on what changed while something else had the focus that
    /// `surface` has now.
    fn returned_to(&mut self, surface: SurfaceId) {
        #[cfg(all(
            feature = "_window",
            not(any(target_family = "wasm", target_os = "android"))
        ))]
        if let Some(theme) = &mut self.desktop_theme
            && theme.focused(&mut self.app)
        {
            self.request_redraws();
        }
        #[cfg(feature = "gpu")]
        if let Some(pane) = self.pane(surface)
            && pane.pacing.uncovered()
        {
            pane.request_redraw();
        }
        #[cfg(not(feature = "gpu"))]
        let _ = surface;
        // Windows and macOS announce no change of the languages or of the
        // reduced-motion setting to the window, so a window that comes back to
        // the front reads them again, which is when a user who changed one
        // returns.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            self.app.set_system_locale(crate::locale::system());
            self.redraw_if_needed();
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if self.motion_watcher_started
            && let Some(pane) = self.panes.first_mut()
        {
            pane.backend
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
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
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
        let keep = self
            .pane(self.root())
            .is_some_and(|pane| pane.devtools.keeps_tree());
        #[cfg(not(feature = "_devtools"))]
        let keep = false;
        let started = Instant::now();
        let mut remounted = None;
        let outcome = patch.apply(|| {
            if !keep {
                remounted = Some(remount(&mut self.app)?);
            }
            self.app.run_hot_patch_hooks();
            self.each(|pane, app| {
                pane.update_ime(app, false);
                pane.request_redraw();
            });
            Ok(())
        });
        self.remount = Some(remount);
        #[cfg(feature = "_devtools")]
        self.record_hot(match outcome {
            Ok(()) => smudge_devtools::HotEvent::Applied {
                took: started.elapsed(),
                remounted,
            },
            Err(reason) => smudge_devtools::HotEvent::Refused(reason),
        });
        #[cfg(not(feature = "_devtools"))]
        let _ = (outcome, started, remounted);
    }

    /// Shows `event` in the devtools of the first window, whose root a patch
    /// builds again.
    #[cfg(all(
        feature = "_devtools",
        feature = "hot-reload",
        feature = "_window",
        target_os = "linux"
    ))]
    fn record_hot(&mut self, event: smudge_devtools::HotEvent) {
        if let Some(pane) = self.pane(self.root()) {
            pane.devtools.record_hot(event);
        }
    }

    /// Shows in the devtools that the patch builder started a patch or
    /// could not build one.
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
    fn hot_build(&mut self, build: crate::hot::Build) {
        #[cfg(feature = "_devtools")]
        self.record_hot(match build {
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
pub(crate) fn apply_appearance(app: &mut App, report: crate::color_scheme::Appearance) {
    app.set_system_color_scheme(report.scheme);
    app.set_system_accent(report.accent);
    app.set_system_contrast(report.contrast);
}

/// Returns the logical size a window with these attributes opens with.
#[cfg(all(
    feature = "_window",
    not(target_os = "android"),
    any(test, feature = "x11", not(target_os = "linux"))
))]
pub(crate) fn opening_size(options: &WindowAttributes) -> Size {
    let mut size = options.size;
    if let Some(min) = options.min_size {
        size.width = size.width.max(min.width);
        size.height = size.height.max(min.height);
    }
    if let Some(max) = options.max_size {
        size.width = size.width.min(max.width);
        size.height = size.height.min(max.height);
    }
    size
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

#[cfg(not(target_arch = "wasm32"))]
/// Returns `size` and `scale`, or an empty size where the app would lay out
/// for another number of pixels than the surface has.
pub(crate) fn usable(size: (u32, u32), scale: f32) -> ((u32, u32), f32) {
    let logical = logical_size(size, scale);
    let exact = |length: f32, pixels: u32| (length * scale).round() as u64 == u64::from(pixels);
    let whole = exact(logical.width, size.0) && exact(logical.height, size.1);
    if whole && scale.is_finite() && scale > 0.0 {
        (size, scale)
    } else {
        ((0, 0), 1.0)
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

#[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
#[path = "driver_tests.rs"]
mod tests;

#[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
#[path = "driver/windows_tests.rs"]
mod windows_tests;
