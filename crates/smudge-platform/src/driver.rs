//! The run loop: when frames run, and what each one does.

use std::num::NonZeroU32;
use std::ops::ControlFlow as ScriptFlow;
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use smudge_core::app::{App, FrameStats};
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Rect, Size};
use smudge_core::input::InputEvent;
use smudge_core::window::{Cursor, WindowCommand, WindowState as Geometry};
use web_time::Instant;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::{CursorGrabMode, CursorIcon, Window};

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::{A11yDelivery, A11yWork};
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
use crate::backend::winit::show_x11;
use crate::backend::winit::{
    Platform, cursor_icon, resize_direction, watch_reduced_motion, window_icon,
};
#[cfg(not(target_family = "wasm"))]
use crate::desktop_theme::watch::DesktopTheme;
use crate::error::PlatformError;
use crate::events::EventTranslator;
use crate::present::{Attempt, PresentStats, PresentStatsHandle, PresentedFrame, Presenter};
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
use crate::window::{EventHook, FrameHook};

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

/// One live window and everything it presents.
pub(crate) struct WindowState {
    /// The browser clipboard shared with the canvas listeners.
    #[cfg(target_arch = "wasm32")]
    pub(crate) browser_clipboard: crate::web_clipboard::BrowserClipboard,
    /// The page and media query callbacks live only as long as this window.
    #[cfg(target_arch = "wasm32")]
    pub(crate) _appearance_listeners: Vec<crate::web_clipboard::Listener>,
    /// The window the surface presents to.
    ///
    /// The shared handle is an `Arc` because the wgpu surface target must be
    /// sendable; everything else in the window stays on the main thread.
    pub(crate) window: Arc<Window>,
    /// The app whose frames the window runs.
    pub(crate) app: App,
    /// Follows desktop sheets for the user's app, never for the devtools panel.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) desktop_theme: DesktopTheme,
    /// The last reported geometry, including the size before maximization.
    pub(crate) geometry: Geometry,
    /// The translator that turns window events into input events.
    pub(crate) translator: EventTranslator,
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
    pub(crate) data_device: Option<WaylandDataDevice>,
    /// The renderer and presentation path the frames go through.
    pub(crate) presenter: Presenter,
    /// What the last present did.
    pub(crate) stats: PresentStats,
    /// Where to publish the statistics, when the caller asked for them.
    pub(crate) stats_handle: Option<PresentStatsHandle>,
    /// The measurement hook to call after every presented frame.
    pub(crate) on_frame: Option<FrameHook>,
    /// The measurement hook to call before every frame.
    pub(crate) on_event: Option<EventHook>,
    /// Pairs scripted input with the resulting frame attempt.
    pub(crate) script: Option<FrameScript>,
    /// Whether the app has run a frame. The event hook waits for that, since
    /// a real event cannot arrive before the app has drawn once, and a hit
    /// test before the first layout has no rectangles to hit.
    pub(crate) rendered: bool,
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
    pub(crate) first_frame_hold: Option<Instant>,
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
    pub(crate) show_after_hold: Option<bool>,
    /// Whether the watcher of the system's reduced-motion setting runs.
    pub(crate) motion_watcher_started: bool,
    /// When the window presents, and how many frames it has presented.
    pub(crate) pacing: Pacing,
    /// The number of physical pixels per logical pixel the app last used.
    pub(crate) scale: f32,
    /// The window's size in physical pixels when the app last used it.
    pub(crate) physical: (u32, u32),
    /// The IME area the window last reported, in logical pixels, or `None`
    /// while no widget reports one.
    pub(crate) ime_area: Option<Rect>,
    /// The scale the IME area was last reported under. The window system
    /// turns the area into physical pixels with the scale of the moment, so
    /// an unchanged logical area is reported again after a scale change.
    pub(crate) ime_scale: f32,
    /// What the text the window last reported to the input method was for.
    pub(crate) ime_purpose: smudge_core::input::ImePurpose,
    /// Whether the window system ignores the purpose of the text, so a
    /// password field keeps the input method off instead.
    pub(crate) ime_off_for_passwords: bool,
    /// Whether the window currently accepts input method input.
    pub(crate) ime_allowed: bool,
    /// Whether the input method stays off until the next frame, after a
    /// remount replaced the text field a composition belonged to.
    pub(crate) ime_held: bool,
    /// The cursor icon the window last showed. The window asks for the icon
    /// only when it changes, so a hover that crosses nodes which show the
    /// same look costs no call into the window system.
    pub(crate) cursor: CursorIcon,
    /// Whether the window last showed the cursor.
    pub(crate) cursor_visible: bool,
    /// Whether the window last locked the pointer for the app.
    pub(crate) pointer_locked: bool,
    /// The devtools overlay, its app, and where input goes.
    #[cfg(feature = "_devtools")]
    pub(crate) devtools: crate::devtools::Devtools,
    /// Whether the overlay was shown or hidden since the last frame, which
    /// the next frame presents even when nothing in it changed.
    #[cfg(feature = "_devtools")]
    pub(crate) toggled: bool,
    /// A signal write can wake a binding before the tree sees its work.
    /// Accessibility waits for that frame and the devtools record it.
    #[cfg(any(
        feature = "_devtools",
        all(feature = "a11y", not(target_arch = "wasm32"))
    ))]
    pub(crate) app_woke: std::rc::Rc<std::cell::Cell<bool>>,
    /// The bridge that maps the app's accessibility projection onto the
    /// platform's, when the platform builds with accessibility.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) adapter: accesskit_winit::Adapter,
    /// Advances synchronously when a reader requests its initial tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) reader_generation: Arc<AtomicUsize>,
    /// The projection that builds the updates the adapter sends.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) a11y: smudge_a11y::Projection,
    /// Pending accessibility delivery for the current reader.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(crate) delivery: A11yDelivery,
}

impl<E, B> Platform<E, B>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    /// Changes the size and the scale the app and the renderer work at.
    pub(crate) fn resize(
        &mut self,
        physical: PhysicalSize<u32>,
        scale: f64,
    ) -> Result<(), PlatformError> {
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
    pub(crate) fn redraw(&mut self, loop_exiting: bool) -> Result<(), PlatformError> {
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
        let over: Option<smudge_core::app::FrameOutput<'_>> = None;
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
    pub(crate) fn wait_for_timers(&mut self, event_loop: &ActiveEventLoop) {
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
    pub(crate) fn fail(&mut self, event_loop: &ActiveEventLoop, error: PlatformError) {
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
    pub(crate) fn hot_patch(&mut self, event_loop: &ActiveEventLoop, patch: crate::hot::Patch) {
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
    pub(crate) fn hot_build(&mut self, build: crate::hot::Build) {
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
    pub(crate) fn handle_a11y_event(&mut self, generation: usize, event: accesskit_winit::Event) {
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
    pub(crate) fn end_first_frame_hold(&mut self) {
        self.first_frame_hold = None;
        if let Some(maximize) = self.show_after_hold.take() {
            show_x11(&self.window, maximize);
        }
        self.window.request_redraw();
    }

    /// Hands `input` to the app, or to the devtools overlay when the
    /// devtools route it there, and shows or hides the overlay when the
    /// input was its key.
    pub(crate) fn dispatch(&mut self, input: InputEvent) {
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
    pub(crate) fn needs_frame(&self) -> bool {
        #[cfg(feature = "_devtools")]
        if self.devtools.needs_frame(&self.app) {
            return true;
        }
        self.app.needs_frame()
    }

    /// Returns the soonest deadline of the app's timers, or of the devtools
    /// overlay's while it shows.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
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
    pub(crate) fn run_due_timers(&mut self) {
        self.app.run_due_timers();
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            self.devtools.app.run_due_timers();
        }
    }

    pub(crate) fn driven(&self) -> bool {
        self.app.has_tick()
            || self.on_event.is_some()
            || self.script.is_some()
            || self.is_animating()
    }

    /// Returns whether a spring of the app, or of the devtools overlay
    /// while it shows, is moving, or the devtools' paint flashes are still
    /// fading, so the window keeps drawing frames.
    pub(crate) fn is_animating(&self) -> bool {
        #[cfg(feature = "_devtools")]
        if self.devtools.is_fading() || self.devtools.is_open() && self.devtools.app.is_animating()
        {
            return true;
        }
        self.app.is_animating()
    }

    pub(crate) fn apply_window_title(&mut self) {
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
    pub(crate) fn release_press(&mut self) {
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
    pub(crate) fn apply_window_commands(&mut self, event_loop: &ActiveEventLoop) {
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
    pub(crate) fn update_cursor(&mut self) {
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
    pub(crate) fn update_ime(&mut self, after_frame: bool) {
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
    pub(crate) fn update_a11y(&mut self, app_woke: bool, before_wait: bool) {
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
    pub(crate) fn finished(&self) -> bool {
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

/// Converts a physical size to logical pixels for `scale`.
pub(crate) fn logical_size(physical: PhysicalSize<u32>, scale: f32) -> Size {
    Size {
        width: physical.width as f32 / scale,
        height: physical.height as f32 / scale,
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

/// The control flow a window that draws its own frames sleeps in until the
/// next one, given when that frame is due.
///
/// A frame that is due, or none at all, waits for events: the redraw the
/// window asked for wakes the loop when the display takes the frame. A
/// deadline left over from an earlier frame would already have passed, and
/// the loop would wake at once again and again until then.
pub(crate) fn frame_flow(decision: WaitDecision) -> ControlFlow {
    match decision {
        WaitDecision::Until(at) => ControlFlow::WaitUntil(at),
        WaitDecision::Now | WaitDecision::Wait => ControlFlow::Wait,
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
