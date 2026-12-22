//! One window of an app, between the app and the window system.

use std::rc::Rc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicUsize;

use smudge_core::app::App;
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::app::FrameOutput;
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::geometry::PixelRect;
use smudge_core::geometry::Rect;
use smudge_core::input::{ImePurpose, InputEvent, Pointer, PointerKind};
use smudge_core::window::{Cursor, WindowCommand, WindowState as Geometry};
use web_time::Instant;

#[cfg(feature = "_devtools")]
use super::frame_record;
use super::{
    DEFAULT_PERIOD, FrameScript, Pacing, WaitDecision, frame_flow, logical_size,
    observe_frame_attempt, observe_size, script_redraw_allowed, wait_decision,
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
use super::{HoldDecision, hold_decision};
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::{A11yDelivery, A11yWork, ReaderEvent};
use crate::backend::{Backend, BackendEvent, SurfaceInfo, SurfaceRequest};
use crate::error::PlatformError;
use crate::present::{PresentStats, PresentStatsHandle, Presenter};
use crate::renderer::RendererChoice;
use crate::window::{EventHook, FrameHook, WindowOptions};

/// One window of the app: what it shows, when it draws and what the window
/// system was last told about it.
///
/// Every method that needs the app gets it from the driver.
pub(crate) struct Pane {
    /// The last reported geometry, including the size before maximization.
    pub(super) geometry: Geometry,
    /// The renderer and presentation path the frames go through, while the
    /// window has a surface.
    pub(super) presenter: Option<Presenter>,
    /// The renderer the next presenter uses.
    pub(super) renderer: RendererChoice,
    /// Whether the next presenter tints what each frame repainted.
    pub(super) show_damage: bool,
    /// What the last present did.
    pub(super) stats: PresentStats,
    /// Where to publish the statistics, when the caller asked for them.
    pub(super) stats_handle: Option<PresentStatsHandle>,
    /// The measurement hook to call after every presented frame.
    pub(super) on_frame: Option<FrameHook>,
    /// The measurement hook to call before every frame.
    pub(super) on_event: Option<EventHook>,
    /// Pairs scripted input with the resulting frame attempt.
    pub(super) script: Option<FrameScript>,
    /// Whether the app has run a frame. The event hook waits for that, since
    /// a real event cannot arrive before the app has drawn once, and a hit
    /// test before the first layout has no rectangles to hit.
    pub(super) rendered: bool,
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
    pub(super) first_frame_hold: Option<Instant>,
    /// When the window presents, and how many frames it has presented.
    pub(super) pacing: Pacing,
    /// The number of physical pixels per logical pixel the app last used.
    pub(super) scale: f32,
    /// The window's size in physical pixels when the app last used it.
    pub(super) physical: (u32, u32),
    /// The IME area the window last reported, in logical pixels, or `None`
    /// while no widget reports one.
    pub(super) ime_area: Option<Rect>,
    /// The scale the IME area was last reported under. The window system
    /// turns the area into physical pixels with the scale of the moment, so
    /// an unchanged logical area is reported again after a scale change.
    pub(super) ime_scale: f32,
    /// What the text the window last reported to the input method was for.
    pub(super) ime_purpose: ImePurpose,
    /// Whether the window system ignores the purpose of the text, so a
    /// password field keeps the input method off instead.
    pub(super) ime_off_for_passwords: bool,
    /// Whether the window currently accepts input method input.
    pub(super) ime_allowed: bool,
    /// Whether the input method stays off until the next frame, after a
    /// remount replaced the text field a composition belonged to.
    pub(super) ime_held: bool,
    /// The cursor the window last showed. The window asks for one only when
    /// it changes, so a hover that crosses nodes which show the same look
    /// costs no call into the window system.
    pub(super) cursor: Cursor,
    /// Whether the window last showed the cursor.
    pub(super) cursor_visible: bool,
    /// Whether the window last locked the pointer for the app.
    pub(super) pointer_locked: bool,
    /// The mouse or the pen that moved last.
    pub(super) pointer: Pointer,
    /// The buffer of the last [`BackendEvent::Input`], for the backend to
    /// fill again.
    pub(crate) spare_inputs: Vec<InputEvent>,
    /// The devtools overlay, its app, and where input goes.
    #[cfg(feature = "_devtools")]
    pub(super) devtools: crate::devtools::Devtools,
    /// Whether the overlay was shown or hidden since the last frame, which
    /// the next frame presents even when nothing in it changed.
    #[cfg(feature = "_devtools")]
    pub(super) toggled: bool,
    /// A signal write can wake a binding before the tree sees its work.
    /// Accessibility waits for that frame and the devtools record it.
    #[cfg(any(
        feature = "_devtools",
        all(feature = "a11y", not(target_arch = "wasm32"))
    ))]
    pub(super) app_woke: std::rc::Rc<std::cell::Cell<bool>>,
    /// Advances synchronously when a reader requests its initial tree.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) reader_generation: Arc<AtomicUsize>,
    /// The projection that builds the updates the adapter sends.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) a11y: smudge_a11y::Projection,
    /// Pending accessibility delivery for the current reader.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) delivery: A11yDelivery,
    /// The window's title, which every new surface shows again.
    pub(super) title: String,
    /// The window's icon, which every new surface shows again.
    pub(super) icon: Option<smudge_core::image::Image>,
    /// The window system. It is dropped last, after everything that draws
    /// to its window.
    pub(crate) backend: Backend,
}

/// What the pacing of the next frame needs to know about a frame.
pub(super) struct Drawn {
    /// Whether the window system took the frame.
    presented: bool,
    /// Whether another frame follows by itself.
    driven: bool,
    /// When the frame started.
    started: Instant,
}

impl Pane {
    /// Creates a window without a presenter for `app`, which is laid out for
    /// `placed`: the extent in physical pixels, the scale and the geometry.
    /// With `opened` the window has a surface already, whose focus the app
    /// learns here.
    pub(super) fn new(
        app: &mut App,
        backend: Backend,
        options: WindowOptions,
        renderer: RendererChoice,
        script: Option<FrameScript>,
        (physical, scale, geometry): ((u32, u32), f32, Geometry),
        #[cfg(feature = "_devtools")] opened: bool,
    ) -> Pane {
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
            if opened {
                app.handle_event(InputEvent::WindowFocus(backend.focused()));
            }
            let mut devtools =
                crate::devtools::Devtools::new(app, logical_size(app.surface_size(), scale), scale);
            devtools.start_repaint(options.repaint);
            let redraw = Rc::clone(&redraw);
            devtools.set_wake(move || redraw());
            devtools
        };
        Pane {
            geometry,
            presenter: None,
            renderer,
            show_damage: options.show_damage,
            stats: PresentStats::default(),
            stats_handle: options.stats,
            on_frame: options.on_frame,
            on_event: options.on_event,
            script,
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
            ime_purpose: ImePurpose::Normal,
            ime_off_for_passwords: false,
            ime_allowed: false,
            ime_held: false,
            cursor: Cursor::Default,
            cursor_visible: true,
            pointer_locked: false,
            pointer: Pointer::MOUSE,
            spare_inputs: Vec::new(),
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
            a11y: smudge_a11y::Projection::new(options.window.title.clone()),
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            delivery: A11yDelivery::default(),
            title: options.window.title,
            icon: options.window.icon,
            backend,
        }
    }

    /// Handles an event about the window's surface.
    pub(super) fn surface_event(
        &mut self,
        app: &mut App,
        event: BackendEvent,
    ) -> Result<(), PlatformError> {
        match event {
            BackendEvent::SurfaceCreated(surface) => {
                let presenter = self.presenter(surface.size)?;
                self.set_viewport(app, surface.size, surface.scale);
                self.attach(app, surface, presenter);
                self.backend.request(SurfaceRequest::Title(&self.title));
                self.backend
                    .request(SurfaceRequest::Icon(self.icon.as_ref()));
            }
            BackendEvent::SurfaceLost => self.detach(app),
            BackendEvent::Configured {
                size,
                scale,
                maximized,
            } => self.resize(app, size, scale, maximized)?,
            BackendEvent::Rescaled {
                size,
                scale,
                maximized,
                position,
            } => {
                self.geometry.position = position;
                self.resize(app, size, scale, maximized)?;
            }
            BackendEvent::Moved(position) => {
                self.geometry.position = position;
                app.set_window_state(self.geometry);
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
            }
            _ => {}
        }
        Ok(())
    }

    /// Returns whether a frame can run now, which takes a surface that no
    /// hold keeps empty. A script draws no further frame once it ended or the
    /// run is `closing`.
    pub(super) fn draws(&self, closing: bool) -> bool {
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
            return false;
        }
        self.presenter.is_some() && script_redraw_allowed(self.script.as_ref(), closing)
    }

    /// Starts presenting to a surface the window system opened. The app is
    /// laid out for its size already.
    pub(super) fn attach(&mut self, app: &mut App, surface: SurfaceInfo, presenter: Presenter) {
        self.geometry = surface.geometry;
        app.set_window_state(self.geometry);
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
        self.dispatch(app, InputEvent::WindowFocus(self.backend.focused()));
    }

    /// Lets go of the surface and of everything the window showed, and keeps
    /// the app.
    ///
    /// The input focus and the pointer go with the surface. A held press, a
    /// composition, a hover and a file drag end here, because the events that
    /// would end them may never arrive.
    pub(super) fn detach(&mut self, app: &mut App) {
        for left in [
            InputEvent::WindowFocus(false),
            InputEvent::PointerLeft {
                pointer: self.pointer,
            },
            InputEvent::FileHoverCancelled,
        ] {
            self.dispatch(app, left);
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
        self.ime_purpose = ImePurpose::Normal;
        self.ime_allowed = false;
        self.cursor = Cursor::Default;
        self.cursor_visible = true;
        self.pointer_locked = false;
    }

    /// Changes the size and the scale the app and the renderer work at.
    pub(super) fn resize(
        &mut self,
        app: &mut App,
        physical: (u32, u32),
        scale: f32,
        maximized: bool,
    ) -> Result<(), PlatformError> {
        self.geometry = observe_size(self.geometry, physical, scale, maximized);
        app.set_window_state(self.geometry);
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
        self.set_viewport(app, physical, scale);
        debug_assert_eq!(
            app.surface_size(),
            physical,
            "the app's surface size must match the resized surface and renderer"
        );
        self.request_redraw();
        Ok(())
    }

    /// Lays the app and the devtools out for a surface of `physical` pixels,
    /// all of which their next frame repaints.
    pub(super) fn set_viewport(&mut self, app: &mut App, physical: (u32, u32), scale: f32) {
        let viewport = logical_size(physical, scale);
        app.set_viewport(viewport, scale);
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
    ///
    /// Returns the frame when it was presented or attempted, which
    /// [`Pane::schedule`] takes.
    pub(super) fn redraw(&mut self, app: &mut App) -> Result<Option<Drawn>, PlatformError> {
        if self.rendered
            && let Some(on_event) = &self.on_event
        {
            (on_event)(app);
        }
        let script_step = self
            .script
            .as_mut()
            .and_then(|script| script.begin(self.rendered, app));
        let paced = app.has_tick() || self.on_event.is_some() || self.script.is_some();
        let driven = paced || self.is_animating(app);
        // A frame the overlay alone asked for records nothing, or recording
        // a frame, which wakes the overlay, would ask for the next.
        #[cfg(feature = "_devtools")]
        let app_wanted = self.app_woke.get() || app.needs_frame() || paced || app.is_animating();
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        self.app_woke.set(false);
        #[cfg(feature = "_devtools")]
        let driven = driven && !std::mem::take(&mut self.toggled);
        #[cfg(feature = "_devtools")]
        self.devtools.apply_switches(app);
        let started = app.now();
        self.pacing.next_frame = None;
        let output = app.frame();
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
            return Ok(None);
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
            self.detach(app);
            return Ok(None);
        }
        let script = script_step.zip(self.script.as_mut());
        let handle = self.stats_handle.as_ref();
        observe_frame_attempt(
            script,
            app.stats(),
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
            self.devtools.capture_app_theme(app);
            let paced = paced || self.is_animating(app);
            if app_wanted {
                self.devtools.record(
                    frame_record(app.stats(), presented.map(|(frame, _)| frame.stats)),
                    paced,
                );
            }
            self.devtools.show_bounds(app, paced);
            let refresh = self.devtools.refresh_needed(app_wanted);
            self.devtools.inspect(app, paced, refresh);
            self.devtools.observe(app, paced, refresh);
            self.devtools.trace(app, Instant::now(), paced);
        }
        let presented = presented.map(|(frame, _)| frame.stats);
        if let Some(stats) = presented {
            self.stats = stats;
            if let Some(on_frame) = &self.on_frame {
                on_frame(app.stats().clone(), stats);
            }
        }
        self.update_ime(app, true);
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        {
            self.apply_window_title(app);
            self.update_a11y(app, woke_during_frame, false);
        }
        Ok(Some(Drawn {
            presented: presented.is_some(),
            driven: paced || self.is_animating(app),
            started,
        }))
    }

    /// Asks for the frame that follows `drawn`, when it needs one.
    ///
    /// A spring the frame set moving keeps the frames coming, and one that
    /// arrived in it lets the window go idle.
    pub(super) fn schedule(&mut self, app: &App, drawn: &Drawn) {
        if self.script.is_some() && self.finished() {
            return;
        }
        if self.pacing.schedule(
            drawn.presented,
            drawn.driven,
            self.script.as_ref(),
            drawn.started,
            app.now(),
        ) {
            self.request_redraw();
        }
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
    pub(super) fn wait_for_timers(&mut self, app: &mut App) -> Option<Instant> {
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
        match hold_decision(self.first_frame_hold, app.now()) {
            HoldDecision::Free => {}
            HoldDecision::Until(deadline) => {
                // Nothing of the app runs during the hold: a paced app would
                // sleep past the deadline, and a timer due at once would ask
                // for a redraw the hold answers with nothing.
                return Some(deadline);
            }
            HoldDecision::Over => {
                self.end_first_frame_hold();
                return None;
            }
        }
        let shown = self.presenter.is_some();
        if !shown && self.backend.timers_need_surface() {
            return None;
        }
        if shown && self.driven(app) {
            let decision = wait_decision(self.pacing.next_frame, app.now());
            if decision == WaitDecision::Now {
                self.pacing.next_frame = None;
                self.request_redraw();
            }
            return frame_flow(decision);
        }
        if self.pacing.retry_due(app.now()) {
            self.request_redraw();
        }
        if wait_decision(self.next_deadline(app), app.now()) == WaitDecision::Now {
            self.run_due_timers(app);
            if self.needs_frame(app) {
                self.request_redraw();
            }
        }
        let deadline = [self.next_deadline(app), self.pacing.retry()]
            .into_iter()
            .flatten()
            .min();
        match wait_decision(deadline, app.now()) {
            WaitDecision::Now if shown => {
                self.request_redraw();
                None
            }
            WaitDecision::Now => Some(app.now() + DEFAULT_PERIOD),
            WaitDecision::Until(deadline) => Some(deadline),
            WaitDecision::Wait => None,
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
    pub(super) fn end_first_frame_hold(&mut self) {
        self.first_frame_hold = None;
        self.backend.request(SurfaceRequest::Show);
        self.request_redraw();
    }

    /// Hands `input` to the app, or to the devtools overlay when the
    /// devtools route it there, and shows or hides the overlay when the
    /// input was its key.
    pub(super) fn dispatch(&mut self, app: &mut App, input: InputEvent) {
        if let InputEvent::PointerMoved { pointer, .. } = &input
            && pointer.kind != PointerKind::Touch
        {
            self.pointer = *pointer;
        }
        #[cfg(feature = "_devtools")]
        if self.devtools.dispatch(app, input) {
            if let Some(presenter) = &mut self.presenter {
                presenter.set_overlay(self.devtools.is_open());
            }
            self.toggled = true;
            self.request_redraw();
        }
        #[cfg(not(feature = "_devtools"))]
        app.handle_event(input);
    }

    /// Returns whether the app, or the devtools overlay while it shows,
    /// has work that needs a frame.
    pub(super) fn needs_frame(&self, app: &App) -> bool {
        #[cfg(feature = "_devtools")]
        if self.devtools.needs_frame(app) {
            return true;
        }
        app.needs_frame()
    }

    /// Returns the soonest deadline of the app's timers, or of the devtools
    /// overlay's while it shows.
    pub(super) fn next_deadline(&self, app: &App) -> Option<Instant> {
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            return match (app.next_deadline(), self.devtools.app.next_deadline()) {
                (Some(app), Some(overlay)) => Some(app.min(overlay)),
                (app, overlay) => app.or(overlay),
            };
        }
        app.next_deadline()
    }

    /// Runs the timers of the app, and of the devtools overlay while it
    /// shows, that are due.
    pub(super) fn run_due_timers(&mut self, app: &mut App) {
        app.run_due_timers();
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            self.devtools.app.run_due_timers();
        }
    }

    /// Returns whether the window draws frame after frame: for a tick, a
    /// measurement hook, a script or something that moves.
    fn driven(&self, app: &App) -> bool {
        app.has_tick() || self.on_event.is_some() || self.script.is_some() || self.is_animating(app)
    }

    /// Returns whether a spring of the app, or of the devtools overlay
    /// while it shows, is moving, or the devtools' paint flashes are still
    /// fading, so the window keeps drawing frames.
    pub(super) fn is_animating(&self, app: &App) -> bool {
        #[cfg(feature = "_devtools")]
        if self.devtools.is_fading() || self.devtools.is_open() && self.devtools.app.is_animating()
        {
            return true;
        }
        app.is_animating()
    }

    /// Hands a title the app set to the window and its accessibility tree. A
    /// window without a surface gets it with the next one.
    fn apply_window_title(&mut self, app: &mut App) {
        if let Some(title) = app.take_window_title() {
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
    pub(super) fn release_press(&mut self, app: &mut App) {
        #[cfg(feature = "_devtools")]
        self.devtools.release_app_press(app);
        #[cfg(not(feature = "_devtools"))]
        app.release_press();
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
    pub(super) fn apply_window_commands(&mut self, app: &mut App) -> bool {
        let mut closing = false;
        let shown = self.presenter.is_some();
        if let Some(icon) = app.take_window_icon() {
            self.icon = icon;
            if shown {
                self.backend
                    .request(SurfaceRequest::Icon(self.icon.as_ref()));
            }
        }
        for (_, command) in app.take_window_commands() {
            match command {
                WindowCommand::Move | WindowCommand::Resize(_) if shown => {
                    if self.backend.request(SurfaceRequest::Command(command)) {
                        self.release_press(app);
                    }
                }
                WindowCommand::ToggleMaximize if shown => {
                    self.backend.request(SurfaceRequest::Command(command));
                    self.geometry.maximized = self.backend.maximized();
                    app.set_window_state(self.geometry);
                }
                WindowCommand::Close => {
                    // Ending the loop on the web would tear down the page's
                    // input handling, and a page cannot close itself.
                    closing = cfg!(not(target_arch = "wasm32"));
                }
                // A command added after this layer is not applied.
                _ => {}
            }
        }
        self.apply_window_title(app);
        closing
    }

    /// Shows the cursor the app asks for, and locks or frees the pointer as
    /// the app asks, when either changed.
    ///
    /// The caller runs this after every event and every frame, because both
    /// can move the hover, change a bound cursor or end a lock without a
    /// pixel changing. A locked pointer stays where it was, or inside the
    /// window where the window system cannot hold it still, and hides.
    pub(super) fn update_cursor(&mut self, app: &mut App) {
        if self.presenter.is_none() {
            return;
        }
        #[cfg(feature = "_devtools")]
        let cursor = self.devtools.cursor(app);
        #[cfg(not(feature = "_devtools"))]
        let cursor = app.cursor();
        let requested = app.pointer_locked();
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
    pub(super) fn update_ime(&mut self, app: &mut App, after_frame: bool) {
        if self.presenter.is_none() {
            return;
        }
        if app.take_ime_reset() {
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
        let (area, purpose) = self.devtools.ime_state(app);
        #[cfg(not(feature = "_devtools"))]
        let (area, purpose) = (app.ime_area(), app.ime_purpose());
        if purpose != self.ime_purpose {
            self.ime_purpose = purpose;
            self.backend.request(SurfaceRequest::ImePurpose(purpose));
        }
        // Where the input method cannot be told the text is a password, a
        // password field takes plain keys, as native password fields do,
        // so no composition window ever sees what is typed.
        let area =
            area.filter(|_| !(self.ime_off_for_passwords && purpose == ImePurpose::Password));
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
    pub(super) fn update_a11y(&mut self, app: &mut App, app_woke: bool, before_wait: bool) {
        if self.presenter.is_none() {
            return;
        }
        match self.delivery.work(
            app,
            app_woke,
            before_wait,
            !before_wait && app_woke && self.driven(app),
        ) {
            A11yWork::Idle => {}
            A11yWork::Redraw => {
                if self.rendered && !self.driven(app) {
                    self.request_redraw();
                }
            }
            A11yWork::Publish => {
                if let Some(update) =
                    self.delivery
                        .update(&mut self.a11y, app, self.physical, self.scale, app_woke)
                {
                    self.backend.update_a11y(|| {
                        self.delivery.accept(
                            &self.reader_generation,
                            update,
                            &mut self.a11y,
                            app,
                            (self.physical, self.scale),
                            app_woke,
                        )
                    });
                }
            }
        }
    }

    /// Returns whether the script or the window's present limit is complete.
    pub(super) fn finished(&self) -> bool {
        self.script.as_ref().is_some_and(|script| script.finished) || self.pacing.reached_limit()
    }

    /// Returns whether a composition event belongs to a composition that was
    /// dropped, for example one in a text field a remount replaced, because
    /// the input method is off. Such an event must reach no editor, and not
    /// the translator either, which would later report the composition's end
    /// to the widget that is composing by then.
    #[cfg(not(target_os = "android"))]
    pub(super) fn drops_composition(&self) -> bool {
        self.ime_held || !self.ime_allowed
    }

    /// Asks the window system for a frame.
    pub(super) fn request_redraw(&self) {
        self.backend.request_redraw();
    }

    /// Asks for a frame when the app or the devtools have work for one.
    pub(super) fn redraw_if_needed(&self, app: &App) {
        if self.needs_frame(app) {
            self.request_redraw();
        }
    }

    /// Hands `event` of the accessibility reader that arrived as number
    /// `generation` to the app, and asks for the frame it needs.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) fn handle_a11y_event(
        &mut self,
        app: &mut App,
        generation: usize,
        event: ReaderEvent,
    ) {
        if self
            .delivery
            .event(app, &self.a11y, &self.reader_generation, generation, event)
        {
            self.redraw_if_needed(app);
        }
    }

    /// Creates the presentation path of a surface of `size` physical pixels.
    pub(super) fn presenter(&self, size: (u32, u32)) -> Result<Presenter, PlatformError> {
        self.backend
            .presenter(self.renderer, size, self.show_damage)
    }

    /// Hands `input` to the app and asks for the frame it needs.
    pub(super) fn input(&mut self, app: &mut App, input: InputEvent) {
        self.dispatch(app, input);
        self.redraw_if_needed(app);
    }
}
