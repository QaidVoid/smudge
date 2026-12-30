//! One window of an app, between the app and the window system.

use std::rc::Rc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use smudge_core::app::{App, FrameOutput};
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::geometry::PixelRect;
use smudge_core::geometry::Rect;
use smudge_core::input::{ImePurpose, InputEvent, Modifiers, Pointer, PointerKind};
use smudge_core::window::{
    Activity, Cursor, OpenUrlError, SurfaceId, WindowCommand, WindowState as Geometry,
};
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use smudge_core::window::{SurfaceRole, ToplevelKind};
use web_time::Instant;

#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
use super::fit::Fit;
#[cfg(feature = "_devtools")]
use super::frame_record;
use super::{
    FrameScript, Pacing, Spacing, WaitDecision, frame_flow, logical_size, observe_frame_attempt,
    observe_size, script_redraw_allowed, wait_decision,
};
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
use super::{HoldDecision, hold_decision};
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::{A11yDelivery, A11yWork, ReaderEvent};
use crate::backend::{Backend, BackendEvent, SurfaceInfo, SurfaceRequest};
use crate::error::PlatformError;
use crate::present::{Attempt, PresentStats, PresentStatsHandle, PresentedFrame, Presenter};
use crate::renderer::RendererChoice;
use crate::window::{EventHook, FrameHook, WindowOptions};

/// How often in a row the answers to links can open more links. What an app
/// opens beyond that waits for the next event.
const LINK_ROUNDS: usize = 16;

/// One window of the app: what it shows, when it draws and what the window
/// system was last told about it.
///
/// Every method that needs the app gets it from the driver.
pub(crate) struct Pane {
    /// The surface the window shows.
    pub(crate) id: SurfaceId,
    /// Whether this is the first window, whose frames run the app's tick.
    first: bool,
    /// How the window follows the size of its content.
    #[cfg(all(
        any(feature = "_window", feature = "embed"),
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(super) fit: Option<Fit>,
    /// Whether the window opened hidden and has not shown since.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) unseen: bool,
    /// The last reported geometry, including the size before maximization.
    pub(crate) geometry: Geometry,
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
    pub(super) first_frame_hold: Option<Instant>,
    /// When the window presents, and how many frames it has presented.
    pub(super) pacing: Pacing,
    /// Whether something else than this window has the person's attention.
    paused: bool,
    /// Whether the app is not active, so what moves on its own stands still.
    pub(super) still: bool,
    /// The number of physical pixels per logical pixel the app last used.
    pub(crate) scale: f32,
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
    pub(crate) devtools: crate::devtools::Devtools,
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
    pub(crate) title: String,
    /// The window's icon, which every new surface shows again.
    pub(super) icon: Option<smudge_core::image::Image>,
    /// Whether the surface was asked to keep the screen on.
    idle_inhibited: bool,
    /// The window system. It is dropped last, after everything that draws
    /// to its window.
    pub(crate) backend: Backend,
}

/// How a window goes on until the next event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pace {
    /// It holds its first frame.
    Held,
    /// It draws frame after frame.
    Driven,
    /// It draws when it is asked to.
    Idle,
}

/// What the pacing of the next frame needs to know about a frame.
pub(super) struct Drawn {
    /// Whether the window system took the frame.
    presented: bool,
    /// Whether another frame follows by itself.
    driven: bool,
    /// When the frame started, or the refresh that it is for.
    started: Instant,
}

impl Pane {
    /// Creates a window without a presenter for the surface `id`, which `app`
    /// acts on and which is laid out for `placed`: the extent in physical pixels, the scale and the geometry.
    /// With `opened` the window has a surface already, whose focus the app
    /// learns here.
    pub(super) fn new(
        id: SurfaceId,
        app: &mut App,
        backend: Backend,
        options: WindowOptions,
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
            let mut devtools = crate::devtools::Devtools::new(
                app,
                logical_size(app.surface_size(), scale),
                scale,
                !backend.is_embedded(),
            );
            devtools.start_repaint(options.repaint);
            let redraw = Rc::clone(&redraw);
            devtools.set_wake(move || redraw());
            devtools
        };
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        let a11y = {
            let mut projection = smudge_a11y::Projection::new(options.window.title.clone());
            if let SurfaceRole::Toplevel(ToplevelKind::Dialog { modal }) = options.window.role {
                projection.set_dialog(modal);
            }
            projection
        };
        Pane {
            id,
            first: id == app.root_surface(),
            #[cfg(all(
                any(feature = "_window", feature = "embed"),
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            fit: Fit::new(&options.window),
            #[cfg(not(target_arch = "wasm32"))]
            unseen: !options.window.visible,
            geometry,
            presenter: None,
            renderer: options.renderer,
            show_damage: options.show_damage,
            stats: PresentStats::default(),
            stats_handle: options.stats,
            on_frame: options.on_frame,
            on_event: options.on_event,
            script,
            rendered: false,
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
            pacing: Pacing {
                drawable: false,
                frame_limit: options.frame_limit,
                frames_presented: 0,
                frame_period: None,
                limited: None,
                next_frame: None,
                covered: false,
                owed: false,
                misses: 0,
            },
            paused: false,
            still: false,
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
            a11y,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            delivery: A11yDelivery::default(),
            title: options.window.title,
            icon: options.window.icon,
            idle_inhibited: false,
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
            BackendEvent::Paused(paused) => self.paused = paused,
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
        if self.first_frame_hold.is_some() {
            return false;
        }
        self.presenter.is_some() && script_redraw_allowed(self.script.as_ref(), closing)
    }

    /// Starts presenting to a surface the window system opened. The app is
    /// laid out for its size already.
    pub(super) fn attach(&mut self, app: &mut App, surface: SurfaceInfo, presenter: Presenter) {
        #[cfg(all(feature = "_window", not(target_os = "android")))]
        self.backend.lend_handles(self.id);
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
        #[cfg(all(
            feature = "a11y",
            any(feature = "wayland", feature = "x11"),
            target_os = "linux"
        ))]
        self.follow_readers(app);
        self.pacing.drawable = surface.size.0 > 0 && surface.size.1 > 0;
        self.pacing.frame_period = self.backend.frame_period();
        self.ime_off_for_passwords = surface.ime_off_for_passwords;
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
        {
            self.first_frame_hold = surface.first_frame_hold;
            if self.first_frame_hold.is_none() {
                self.request_redraw();
            }
        }
        #[cfg(not(all(
            feature = "_window",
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
    /// The input focus and the pointer go with the surface, and the screen may
    /// go off, whoever in the window still asks to keep it on.
    pub(super) fn detach(&mut self, app: &mut App) {
        self.let_go(app);
        if std::mem::take(&mut self.idle_inhibited) {
            self.backend.request(SurfaceRequest::InhibitIdle(false));
        }
        self.presenter = None;
        #[cfg(all(
            feature = "a11y",
            any(feature = "wayland", feature = "x11"),
            target_os = "linux"
        ))]
        self.follow_readers(app);
        self.pacing.lose_surface();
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

    /// Ends the focus, held modifiers, a held press, a composition, a hover and a
    /// file drag, because the events that would end them may never arrive.
    pub(super) fn let_go(&mut self, app: &mut App) {
        for left in [
            InputEvent::ModifiersChanged(Modifiers::default()),
            InputEvent::WindowFocus(false),
            InputEvent::PointerLeft {
                pointer: self.pointer,
            },
            InputEvent::FileHoverCancelled,
        ] {
            self.dispatch(app, left);
        }
    }

    /// Returns where the app stands as far as this window tells.
    pub(super) fn activity(&self) -> Activity {
        if self.is_stopped() {
            Activity::Stopped
        } else if self.paused {
            Activity::Paused
        } else {
            Activity::Active
        }
    }

    /// Returns whether nobody looks at the app through this window, which has
    /// no surface.
    pub(super) fn is_stopped(&self) -> bool {
        !self.is_shown() && self.backend.stops_without_surface()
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
        self.geometry.fullscreen = self.backend.fullscreen();
        self.geometry.tiled = self.backend.tiled();
        self.geometry.active = self.backend.active();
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
    /// The frame counts as the one at `refreshed`, or at the moment. Returns it
    /// when it was presented or attempted, which [`Pane::schedule`] takes.
    pub(super) fn redraw(
        &mut self,
        app: &mut App,
        refreshed: Option<Instant>,
    ) -> Result<Option<Drawn>, PlatformError> {
        self.redraw_with(app, refreshed, |presenter, frame, over, driven| {
            presenter.render_and_present(frame, over, driven)
        })
    }

    /// Runs one frame as [`Pane::redraw`] does and presents it with `present`,
    /// which takes the arguments of [`Presenter::render_and_present`].
    pub(super) fn redraw_with(
        &mut self,
        app: &mut App,
        refreshed: Option<Instant>,
        present: impl FnOnce(
            &mut Presenter,
            &FrameOutput<'_>,
            Option<&FrameOutput<'_>>,
            bool,
        ) -> Result<Attempt<(PresentedFrame, Duration)>, PlatformError>,
    ) -> Result<Option<Drawn>, PlatformError> {
        if self.rendered
            && let Some(on_event) = &self.on_event
        {
            (on_event)(app);
        }
        let script_step = self
            .script
            .as_mut()
            .and_then(|script| script.begin(self.rendered, app));
        let paced = self.is_paced(app);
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
        let areas = self.presenter.as_ref().is_none_or(Presenter::reads_areas);
        #[cfg(feature = "_devtools")]
        let areas = areas || self.devtools.is_open();
        app.set_damage_areas(areas);
        #[cfg(not(target_arch = "wasm32"))]
        let blur = app.frame_blur();
        #[cfg(all(feature = "wayland", target_os = "linux"))]
        let shape = app.frame_shape();
        let started = app.now();
        self.pacing.begin();
        let output = match refreshed {
            Some(refreshed) => app.frame_at(refreshed),
            None => app.frame(),
        };
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        let woke_during_frame = self.app_woke.get();
        #[cfg(not(target_arch = "wasm32"))]
        if !super::is_cover(self.id)
            && let Some(blur) = blur.take()
        {
            self.backend.request(SurfaceRequest::Command(blur));
        }
        #[cfg(all(feature = "wayland", target_os = "linux"))]
        if let Backend::Layer(window) = &self.backend {
            window.reshape(shape.borrow().clone());
        }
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
        let over: Option<FrameOutput<'_>> = None;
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
            present(presenter, &output, over.as_ref(), driven)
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
            started: refreshed.unwrap_or(started),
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
            self.spacing(app),
            self.script.as_ref(),
            drawn.started,
            app.now(),
        ) {
            self.request_redraw();
        }
    }

    /// Returns how far apart the app's limit keeps the frames, if it has one
    /// that the display does not keep to by itself.
    fn spacing(&self, app: &App) -> Option<Spacing> {
        let rate = self.backend.refresh_rate();
        Spacing::new(app.frame_rate_limit()?, rate.or_else(|| app.refresh_rate()))
    }

    /// Asks for the frame that is due, and returns how the window goes on and
    /// when it starts its next frame by itself, if it does.
    ///
    /// A present the surface missed is attempted again when that is due.
    pub(super) fn pace(&mut self, app: &App) -> (Pace, Option<Instant>) {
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
        match hold_decision(self.first_frame_hold, app.now()) {
            HoldDecision::Free => {}
            HoldDecision::Until(deadline) => return (Pace::Held, Some(deadline)),
            HoldDecision::Over => {
                self.end_first_frame_hold();
                return (Pace::Held, None);
            }
        }
        if self.pacing.limited.is_some() && self.pacing.loosen(self.spacing(app)) {
            self.request_redraw();
        }
        if self.is_shown() && self.driven(app) {
            let decision = wait_decision(self.pacing.next_frame, app.now());
            if decision == WaitDecision::Now {
                self.pacing.next_frame = None;
                self.request_redraw();
            }
            return (Pace::Driven, frame_flow(decision));
        }
        if self.pacing.retry_due(app.now()) {
            self.request_redraw();
        }
        (Pace::Idle, self.pacing.retry())
    }

    /// Returns whether the window holds its first frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn is_held(&self) -> bool {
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
        return self.first_frame_hold.is_some();
        #[cfg(not(all(
            feature = "_window",
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        )))]
        false
    }

    /// Returns the extent of the surface in physical pixels, while there is
    /// something to draw on.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn pixel_size(&self) -> Option<(u32, u32)> {
        (self.is_shown() && self.pacing.drawable).then_some(self.physical)
    }

    /// Returns the frames a host program draws, while the surface has a size.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn frames(&mut self) -> Option<&mut crate::embed::target::Frames> {
        match &mut self.presenter {
            Some(Presenter::Embedded(frames)) => Some(frames),
            _ => None,
        }
    }

    /// Returns whether the window has a surface.
    pub(crate) fn is_shown(&self) -> bool {
        self.presenter.is_some()
    }

    /// Ends the hold on the first frame, shows the window on X11 when it
    /// waited for that, and asks for the first frame.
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
    pub(super) fn end_first_frame_hold(&mut self) {
        self.first_frame_hold = None;
        self.backend.request(SurfaceRequest::Show);
        self.request_redraw();
    }

    /// Hands `input` to the app, or to the devtools overlay when the
    /// devtools route it there, and shows or hides the overlay when the
    /// input was its key. While a modal dialog blocks the window, neither
    /// hears of it.
    pub(crate) fn dispatch(&mut self, app: &mut App, input: InputEvent) {
        #[cfg(all(
            feature = "a11y",
            any(feature = "wayland", feature = "x11"),
            target_os = "linux"
        ))]
        if let InputEvent::WindowFocus(focused) = input {
            match &self.backend {
                #[cfg(feature = "wayland")]
                Backend::Layer(window) => window.tell_focus(focused),
                #[cfg(feature = "x11")]
                Backend::X11(window) => window.tell_focus(focused),
                _ => {}
            }
        }
        if !app.takes(&input) {
            return;
        }
        if let InputEvent::PointerMoved { pointer, .. } = &input
            && pointer.kind != PointerKind::Touch
        {
            self.pointer = *pointer;
        }
        if self.backend.is_embedded() {
            app.handle_event(input);
            return;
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

    /// Returns the soonest deadline of the devtools overlay's timers while it
    /// shows.
    pub(super) fn overlay_deadline(&self) -> Option<Instant> {
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            return self.devtools.app.next_deadline();
        }
        None
    }

    /// Runs the timers of the devtools overlay that are due while it shows.
    pub(super) fn run_overlay_timers(&mut self) {
        #[cfg(feature = "_devtools")]
        if self.devtools.is_open() {
            self.devtools.app.run_due_timers();
        }
    }

    /// Returns whether the window's frames run a tick of the app.
    fn ticks(&self, app: &App) -> bool {
        self.first && app.has_tick()
    }

    /// Returns whether the window draws frame after frame: for a tick, a
    /// measurement hook, a script or something that moves.
    pub(super) fn driven(&self, app: &App) -> bool {
        self.is_paced(app) || self.is_animating(app)
    }

    /// Returns whether the window draws frame after frame although nothing in
    /// it moves, which it does not while the app stands still.
    fn is_paced(&self, app: &App) -> bool {
        !self.still && (self.ticks(app) || self.on_event.is_some() || self.script.is_some())
    }

    /// Returns whether a spring of the app, or of the devtools overlay
    /// while it shows, is moving, or the devtools' paint flashes are still
    /// fading, so the window keeps drawing frames. While the app is not active,
    /// they stand still.
    pub(super) fn is_animating(&self, app: &App) -> bool {
        if self.still {
            return false;
        }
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
            self.set_title(title);
            if self.is_shown() || self.backend.keeps_its_place() {
                self.backend.request(SurfaceRequest::Title(&self.title));
            }
        }
    }

    /// Names the window `title` in its accessibility tree and for the next
    /// surface.
    pub(crate) fn set_title(&mut self, title: String) {
        self.title = title;
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        {
            self.a11y.set_title(self.title.clone());
            self.delivery.full = true;
        }
    }

    /// Takes the state the host reports for the window, whose size stays.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn set_window_state(&mut self, app: &mut App, state: Geometry) {
        self.geometry = state.with_size(self.geometry.size);
        app.set_window_state(self.geometry);
    }

    /// Ends the press the window system took over from the app.
    pub(super) fn release_press(&mut self, app: &mut App) {
        #[cfg(feature = "_devtools")]
        self.devtools.release_app_press(app);
        #[cfg(not(feature = "_devtools"))]
        app.release_press();
    }

    /// Carries out a window command of the app.
    ///
    /// The caller runs this during the event whose handler queued the
    /// command, because the window system honors an interactive move or
    /// resize only while the press that started it is being reported. A
    /// refused move or resize leaves the window where it is, which is the
    /// behavior of a compositor that offers no interactive move, so the
    /// errors carry nothing the app could act on. A call that succeeds hands
    /// the press to the window system, whose release then never reaches the
    /// app, so the app's press ends here. Some window systems report success
    /// and refuse the gesture later; the release that then arrives reaches
    /// no handler, because the app ignores the release of a press it ended.
    ///
    /// Without a surface only a command that says how the window shows next is
    /// carried out.
    pub(super) fn apply_command(&mut self, app: &mut App, command: WindowCommand) {
        let places = matches!(
            command,
            WindowCommand::MoveTo(_)
                | WindowCommand::SetLayer(_)
                | WindowCommand::SetVisible(_)
                | WindowCommand::SetInputRegion(_)
                | WindowCommand::SetBackgroundBlur(_)
                | WindowCommand::SetSize(_)
                | WindowCommand::SetMinSize(_)
                | WindowCommand::SetMaxSize(_)
                | WindowCommand::SetFullscreen(_)
                | WindowCommand::SetPosition(_)
                | WindowCommand::SetLevel(_)
                | WindowCommand::SetTaskbar(_)
                | WindowCommand::ToggleMaximize
                | WindowCommand::SetResizable(_)
        );
        if !self.is_shown() && !(places && self.backend.keeps_its_place()) {
            return;
        }
        match command {
            WindowCommand::Move | WindowCommand::Resize(_) => {
                if self.backend.request(SurfaceRequest::Command(command)) {
                    self.release_press(app);
                }
            }
            WindowCommand::ToggleMaximize => {
                self.backend.request(SurfaceRequest::Command(command));
                if self.is_shown() {
                    self.geometry.maximized = self.backend.maximized();
                    app.set_window_state(self.geometry);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            WindowCommand::SetVisible(visible) => {
                let is_taken = self.backend.request(SurfaceRequest::Command(command));
                self.unseen &= !(is_taken && visible);
            }
            WindowCommand::SetResizable(resizable) => {
                if self.backend.request(SurfaceRequest::Command(command)) {
                    self.geometry.resizable = resizable;
                    app.set_window_state(self.geometry);
                }
            }
            WindowCommand::Focus
            | WindowCommand::Minimize
            | WindowCommand::SetInputRegion(_)
            | WindowCommand::SetBackgroundBlur(_)
            | WindowCommand::SetSize(_)
            | WindowCommand::SetMinSize(_)
            | WindowCommand::SetMaxSize(_)
            | WindowCommand::SetFullscreen(_)
            | WindowCommand::SetPosition(_)
            | WindowCommand::SetLevel(_)
            | WindowCommand::SetTaskbar(_)
            | WindowCommand::RequestAttention
            | WindowCommand::MoveTo(_)
            | WindowCommand::SetLayer(_)
            | WindowCommand::ShowMenu(_) => {
                self.backend.request(SurfaceRequest::Command(command));
            }
            // A command added after this layer is not applied.
            _ => {}
        }
    }

    /// Asks for the size of the content, if the window follows it and it is another
    /// one than before.
    #[cfg(all(
        any(feature = "_window", feature = "embed"),
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(super) fn fit_content(&mut self, app: &mut App) {
        if !self.is_shown() && !self.backend.keeps_its_place() {
            return;
        }
        if self.rendered {
            self.fit.take_if(|fit| !fit.lasts());
        }
        let size = self.fit.as_mut().and_then(|fit| fit.ask(app));
        if let Some(size) = size {
            self.apply_command(app, WindowCommand::SetSize(size));
        }
    }

    /// Hands on what the app asks of the system, and shows the title, the icon
    /// and the cursor it asks for. Without a surface an icon waits for the next one,
    /// and so does a title where the backend does not keep it.
    pub(super) fn apply_look(&mut self, app: &mut App) {
        self.apply_requests(app);
        if let Some(icon) = app.take_window_icon() {
            self.icon = icon;
            if self.is_shown() {
                self.backend
                    .request(SurfaceRequest::Icon(self.icon.as_ref()));
            }
        }
        self.apply_window_title(app);
        self.update_cursor(app);
    }

    /// Hands on what the app asks of the system beyond its window. Without a
    /// surface nobody sees the app, so no link opens, no finger feels anything and
    /// the next surface hears whether to keep the screen on.
    pub(super) fn apply_requests(&mut self, app: &mut App) {
        let shown = self.is_shown();
        for _ in 0..LINK_ROUNDS {
            let links = app.take_url_requests();
            if links.is_empty() {
                break;
            }
            for link in links {
                if shown {
                    self.backend.request(SurfaceRequest::OpenUrl(link));
                } else {
                    link.answer(Err(OpenUrlError::Unavailable));
                }
            }
        }
        if let Some(haptic) = app.take_haptic().filter(|_| shown) {
            self.backend.request(SurfaceRequest::Haptic(haptic));
        }
        let inhibited = app.idle_inhibited();
        if shown && inhibited != self.idle_inhibited {
            self.idle_inhibited = inhibited;
            self.backend.request(SurfaceRequest::InhibitIdle(inhibited));
        }
    }

    /// Shows the cursor the app asks for, and locks or frees the pointer as
    /// the app asks, when either changed.
    ///
    /// The caller runs this after every event and every frame, because both
    /// can move the hover, change a bound cursor or end a lock without a
    /// pixel changing. A locked pointer stays where it was, or inside the
    /// window where the window system cannot hold it still, and hides.
    pub(crate) fn update_cursor(&mut self, app: &mut App) {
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
        let locked = self.pointer_locked && !self.backend.hides_locked_pointer();
        let visible = !locked && cursor != Cursor::Hidden;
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
    pub(crate) fn update_ime(&mut self, app: &mut App, after_frame: bool) {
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
        if self.presenter.is_none() || self.backend.asks_for_a11y() || app.shows_overlay() {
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

    /// Returns the accessibility update that the owner of the surface is due.
    /// The first call starts to follow the tree and returns all of it, and so
    /// does one that wants it `anew`.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) fn take_a11y_update(
        &mut self,
        app: &mut App,
        anew: bool,
    ) -> Option<accesskit::TreeUpdate> {
        if self.presenter.is_none() || !self.rendered || app.shows_overlay() {
            return None;
        }
        if anew || !self.delivery.is_active() {
            self.delivery = A11yDelivery::activate(app);
        }
        let woke = self.app_woke.get();
        let driven = woke && self.driven(app);
        if self.delivery.work(app, woke, false, driven) != A11yWork::Publish {
            return None;
        }
        self.delivery
            .update(&mut self.a11y, app, self.physical, self.scale, woke)
    }

    /// Carries out `request` for the owner of the surface, and returns whether
    /// the app did what it asks for. Nobody has seen the tree it speaks of
    /// before [`Pane::take_a11y_update`] returned one.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) fn run_a11y_action(
        &mut self,
        app: &mut App,
        request: accesskit::ActionRequest,
    ) -> bool {
        if !self.delivery.is_active() {
            return false;
        }
        let done = crate::a11y_actions::dispatch(app, &self.a11y, request);
        self.redraw_if_needed(app);
        done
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
    #[cfg(all(
        feature = "_window",
        not(target_os = "android"),
        any(test, feature = "x11", not(target_os = "linux"))
    ))]
    pub(crate) fn drops_composition(&self) -> bool {
        self.ime_held || !self.ime_allowed
    }

    /// Follows the window that the backend shows again, which can be another one and
    /// have new accessibility readers.
    #[cfg(all(
        feature = "_window",
        not(any(target_arch = "wasm32", target_os = "android", target_os = "linux"))
    ))]
    pub(crate) fn follow_new_window(&mut self) {
        self.backend.lend_handles(self.id);
        #[cfg(feature = "a11y")]
        {
            let generation = self.backend.reader_generation();
            if !Arc::ptr_eq(&generation, &self.reader_generation) {
                self.reader_generation = generation;
                self.delivery = A11yDelivery::default();
            }
        }
    }

    /// Asks the window system for a frame.
    pub(crate) fn request_redraw(&self) {
        self.backend.request_redraw();
    }

    /// Asks for a frame when the app or the devtools have work for one.
    pub(crate) fn redraw_if_needed(&self, app: &App) {
        if self.needs_frame(app) {
            self.request_redraw();
        }
    }

    /// Lets assistive technology read the window while it shows and may be read, on
    /// the backend that decides that for each window.
    #[cfg(all(
        feature = "a11y",
        any(feature = "wayland", feature = "x11"),
        target_os = "linux"
    ))]
    pub(crate) fn follow_readers(&mut self, app: &App) {
        let shows = self.presenter.is_some() && !app.shows_overlay();
        let readers = match &self.backend {
            #[cfg(feature = "wayland")]
            Backend::Layer(window) => window.follow_readers(shows),
            #[cfg(feature = "x11")]
            Backend::X11(window) => window.follow_readers(shows),
            _ => return,
        };
        if let Some(readers) = readers {
            self.reader_generation = readers;
            self.delivery = A11yDelivery::default();
        }
    }

    /// Hands `event` of the accessibility reader that arrived as number
    /// `generation` to the app, and asks for the frame it needs. Nobody acts on a
    /// window without a surface.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) fn handle_a11y_event(
        &mut self,
        app: &mut App,
        generation: usize,
        event: ReaderEvent,
    ) {
        if self.presenter.is_none() && matches!(event, ReaderEvent::ActionRequested(_)) {
            return;
        }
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
    pub(crate) fn input(&mut self, app: &mut App, input: InputEvent) {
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
        let dragging = app.is_dragging_out();
        self.dispatch(app, input);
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
        self.follow_drag(app, dragging);
        self.redraw_if_needed(app);
    }
}
