//! A window system in memory, which a test drives by hand.
//!
//! [`FakeLoop`] stands in for the event loop. It runs on a virtual clock:
//! sleeping until an instant moves the clock there, and sleeping without one
//! blocks the test's thread until another thread wakes the loop.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::Duration;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use smudge_core::app::{App, FrameOutput, RepaintMode};
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, PixelRect, Size};
use smudge_core::timer::VirtualClock;
use smudge_core::window::{
    Capability, Output, SurfaceError, SurfaceId, UrlRequest, WindowState as Geometry,
};
use web_time::Instant;

use super::{Backend, BackendEvent, PlatformEvent, SurfaceInfo, SurfaceRequest, Waker};
use crate::driver::{Driver, Setup};
use crate::error::{BackendError, PlatformError};
use crate::handle::NativeWindow;
use crate::present::{Attempt, CpuFrames, FrameCause, PresentStats, PresentedFrame, Presenter};
use crate::renderer::RendererChoice;
use crate::window::WindowOptions;

/// How long a test waits for another thread before it fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// What the window shows and what was asked of it.
#[derive(Default)]
pub(crate) struct Screen {
    /// Whether the window has a surface.
    pub(crate) open: Cell<bool>,
    /// Whether the window has the input focus.
    pub(crate) focused: Cell<bool>,
    /// Whether creating a presenter fails.
    pub(crate) refuses: Cell<bool>,
    /// Whether the window is covered, so a redraw waits until it is not.
    pub(crate) covered: Cell<bool>,
    /// Whether the window system holds back each redraw after the first until
    /// the display took the last one.
    pub(crate) paced: Cell<bool>,
    /// Whether the display has not taken the last redraw.
    pub(crate) shows: Cell<bool>,
    /// Whether the presenter fails to take a new size.
    pub(crate) breaks: Cell<bool>,
    /// Whether the app stops while the window has no surface.
    pub(crate) stops: Cell<bool>,
    /// Whether the presenter draws every changed frame as a whole.
    pub(crate) whole: Cell<bool>,
    /// Whether a redraw was asked for and has not run yet.
    redraw: Cell<bool>,
    /// How many redraws ran, whether or not they presented a frame.
    pub(crate) redraws: Cell<usize>,
    /// The pixels of the last present.
    pub(crate) pixels: RefCell<Vec<u32>>,
    /// The damage of every presented frame.
    pub(crate) presents: RefCell<Vec<Vec<PixelRect>>>,
    /// Every request that reached the window, as text.
    pub(crate) requests: RefCell<Vec<String>>,
    /// What was asked of the window system about drags, as text.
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
    pub(crate) drags: RefCell<Vec<String>>,
    /// The links that reached the window, which nobody answers.
    links: RefCell<Vec<UrlRequest>>,
    /// Whether the window opens no links and runs no drags.
    pub(crate) declines: Cell<bool>,
    /// How many presenters exist.
    pub(crate) presenters: Cell<usize>,
    /// What the window system says it can do.
    pub(crate) capabilities: &'static [Capability],
}

impl Screen {
    /// Returns whether the window system answers a redraw request now.
    fn may_redraw(&self) -> bool {
        !self.covered.get() && !self.shows.get()
    }
}

/// The native handles of a [`FakeWindow`], which has none to lend.
#[derive(Default)]
pub(crate) struct FakeHandles;

impl HasWindowHandle for FakeHandles {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Err(HandleError::NotSupported)
    }
}

impl HasDisplayHandle for FakeHandles {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::NotSupported)
    }
}

/// The backend's side of the window.
pub(crate) struct FakeWindow {
    screen: Rc<Screen>,
    handles: Arc<FakeHandles>,
}

impl FakeWindow {
    /// Returns what the window system says it can do.
    pub(super) fn capabilities(&self) -> &[Capability] {
        self.screen.capabilities
    }

    /// Returns whether the app stops while the window has no surface.
    pub(super) fn stops_without_surface(&self) -> bool {
        self.screen.stops.get()
    }

    /// Records `request`, which a window without a surface refuses.
    pub(super) fn request(&mut self, request: SurfaceRequest<'_>) -> bool {
        let hides = self.screen.capabilities.contains(&Capability::Hide);
        assert!(
            self.screen.open.get() || hides && matches!(request, SurfaceRequest::Command(_)),
            "a window without a surface was asked for {request:?}"
        );
        self.screen
            .requests
            .borrow_mut()
            .push(format!("{request:?}"));
        if let SurfaceRequest::OpenUrl(link) = request {
            if self.screen.declines.get() {
                return false;
            }
            self.screen.links.borrow_mut().push(link);
        }
        true
    }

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
    /// Runs `out`, unless the window system refuses, and records what it is.
    pub(crate) fn start_drag(&self, out: &smudge_core::app::DragOut) -> bool {
        let mut drags = self.screen.drags.borrow_mut();
        drags.push(format!("{:?} {:?}", out.payload, out.actions));
        !self.screen.declines.get()
    }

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
    /// Records the picture beside the pointer.
    pub(crate) fn show_drag(&self, icon: &crate::drag_out::DragIcon) {
        let (width, height) = icon.size;
        let (first, scale) = (icon.pixels[0], icon.scale);
        let icon = format!(
            "icon {width}x{height} {first:08x} at {:?}, {scale}",
            icon.at
        );
        self.screen.drags.borrow_mut().push(icon);
    }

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
    /// Records that the app took its drag back.
    pub(crate) fn end_drag(&self) {
        self.screen.drags.borrow_mut().push(String::from("end"));
    }

    /// Lends handles that name this window to the code of `surface`.
    pub(super) fn lend_handles(&self, surface: SurfaceId) {
        crate::handle::opened(
            surface,
            Arc::downgrade(&self.handles) as Weak<dyn NativeWindow>,
        );
    }

    pub(super) fn focused(&self) -> bool {
        self.screen.focused.get()
    }

    /// Asks for a redraw while the window has a surface.
    pub(super) fn request_redraw(&self) {
        self.screen.redraw.set(self.screen.open.get());
    }

    /// Returns what does the same as [`FakeWindow::request_redraw`].
    pub(super) fn redraw_handle(&self) -> Rc<dyn Fn()> {
        let screen = Rc::clone(&self.screen);
        Rc::new(move || screen.redraw.set(screen.open.get()))
    }

    /// Creates a presenter for a surface of `width` by `height` physical
    /// pixels, or fails while the window refuses.
    pub(super) fn presenter(
        &self,
        (width, height): (u32, u32),
        show_damage: bool,
    ) -> Result<Presenter, PlatformError> {
        if self.screen.refuses.get() {
            return Err(BackendError::new("the presenter could not be created", "refused").into());
        }
        self.screen.presenters.set(self.screen.presenters.get() + 1);
        let mut presenter = FakePresenter {
            frames: CpuFrames::new(width, height, show_damage),
            size: (width, height),
            buffer: Vec::new(),
            age: 0,
            screen: Rc::clone(&self.screen),
        };
        presenter.clear();
        Ok(Presenter::Fake(Box::new(presenter)))
    }
}

/// Presents frames to a [`Screen`] through one buffer that keeps its pixels.
pub(crate) struct FakePresenter {
    pub(crate) frames: CpuFrames,
    size: (u32, u32),
    buffer: Vec<u32>,
    /// How many presents ago the buffer was drawn, or zero for a new one.
    age: u8,
    screen: Rc<Screen>,
}

impl FakePresenter {
    /// Fills a new buffer with a color no frame shows.
    fn clear(&mut self) {
        self.buffer = vec![0x00ab_cdef; self.size.0 as usize * self.size.1 as usize];
        self.age = 0;
    }

    /// Takes the surface's new size, whose buffer holds no frame yet.
    pub(crate) fn resize(&mut self, width: u32, height: u32) -> Result<(), PlatformError> {
        if self.screen.breaks.get() {
            return Err(BackendError::new("the surface could not be resized", "broken").into());
        }
        self.size = (width, height);
        self.frames.resize(width, height);
        self.clear();
        Ok(())
    }

    /// Returns whether the presenter reads the areas that changed.
    pub(crate) fn reads_areas(&self) -> bool {
        !self.screen.whole.get()
    }

    /// Draws `frame` as a window does and records what it showed.
    ///
    /// # Panics
    ///
    /// Panics when the window has no surface.
    pub(crate) fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        cause: FrameCause,
    ) -> Attempt<(PresentedFrame, Duration)> {
        assert!(self.screen.open.get(), "a frame needs a surface");
        if self.frames.skips(frame, over, cause.skips_unchanged(false)) {
            return Attempt::Skipped;
        }
        let drawn = self.frames.draw(frame, over, self.age, &mut self.buffer);
        self.frames.presented(frame);
        self.age = 1;
        self.screen.pixels.borrow_mut().clone_from(&self.buffer);
        self.screen
            .presents
            .borrow_mut()
            .push(frame.damage.to_vec());
        Attempt::Presented((
            PresentedFrame {
                stats: PresentStats::default(),
                coverage: drawn.coverage,
            },
            drawn.overlay,
        ))
    }
}

impl Drop for FakePresenter {
    fn drop(&mut self) {
        self.screen.presenters.set(self.screen.presenters.get() - 1);
    }
}

/// The event loop of a [`FakeWindow`].
pub(crate) struct FakeLoop {
    pub(crate) screen: Rc<Screen>,
    /// The windows opened after the first one.
    pub(crate) others: Vec<(SurfaceId, Rc<Screen>)>,
    /// The windows asked for that the window system refused.
    pub(crate) refused: Vec<SurfaceId>,
    /// Whether the window system refuses further windows.
    pub(crate) refuses_windows: bool,
    /// Whether creating a presenter for a further window fails.
    pub(crate) refuses_presenters: bool,
    /// The monitors that an app knows from the start.
    pub(crate) outputs: Vec<Output>,
    pub(crate) clock: VirtualClock,
    /// How long the clock says each frame takes.
    pub(crate) frame_time: Duration,
    pub(crate) waker: Waker,
    posted: Receiver<PlatformEvent>,
    events: VecDeque<BackendEvent>,
    /// How long the next surface holds its first frame.
    #[cfg_attr(
        any(windows, target_os = "macos"),
        expect(dead_code, reason = "no first frame waits there")
    )]
    pub(crate) hold: Option<Duration>,
    /// Hears that the loop is about to sleep without an end.
    pub(crate) asleep: Option<Sender<()>>,
    /// How many posted events the loop has handed over.
    pub(crate) wakes: usize,
}

impl FakeLoop {
    /// Creates a loop whose window has no surface yet and gets the input focus
    /// with one.
    pub(crate) fn new() -> FakeLoop {
        FakeLoop::with_capabilities(&[Capability::SeveralWindows, Capability::Toplevel])
    }

    /// Creates a loop as [`FakeLoop::new`] does, of a window system that can
    /// do what `capabilities` name.
    pub(crate) fn with_capabilities(capabilities: &'static [Capability]) -> FakeLoop {
        let (post, posted) = channel();
        let screen = Screen {
            capabilities,
            ..Screen::default()
        };
        screen.focused.set(true);
        FakeLoop {
            screen: Rc::new(screen),
            others: Vec::new(),
            refused: Vec::new(),
            refuses_windows: false,
            refuses_presenters: false,
            outputs: Vec::new(),
            clock: VirtualClock::new(Instant::now()),
            frame_time: Duration::ZERO,
            waker: Waker::new(move |event| {
                let _ = post.send(event);
            }),
            posted,
            events: VecDeque::new(),
            hold: None,
            asleep: None,
            wakes: 0,
        }
    }

    /// Starts an app that has no surface yet.
    pub(crate) fn start<E: IntoElement + 'static>(
        &self,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Driver {
        self.start_with(WindowOptions::default(), build, configure)
    }

    /// Starts an app with `options` that has no surface yet.
    pub(crate) fn start_with<E: IntoElement + 'static>(
        &self,
        options: WindowOptions,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Driver {
        self.open(options, None, build, configure)
            .expect("an app without a surface has nothing to fail")
    }

    /// Starts an app whose window has a surface of `size` physical pixels
    /// already.
    pub(crate) fn start_open<E: IntoElement + 'static>(
        &self,
        options: WindowOptions,
        size: (u32, u32),
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Result<Driver, PlatformError> {
        self.screen.open.set(true);
        self.open(options, Some(self.surface(size, 1.0)), build, configure)
    }

    fn open<E: IntoElement + 'static>(
        &self,
        options: WindowOptions,
        surface: Option<SurfaceInfo>,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Result<Driver, PlatformError> {
        let clock = self.clock.clone();
        let setup = Setup {
            options: WindowOptions {
                window: options.window.clear_color(Color::WHITE),
                repaint: RepaintMode::Damage,
                ..options
            },
            renderer: RendererChoice::Cpu,
            #[cfg(not(target_family = "wasm"))]
            #[cfg(feature = "_window")]
            desktop_theme: None,
            build: Box::new(move |config, prepare| {
                App::prepared(config, clock.into(), prepare, build)
            }),
            configure: Box::new(configure),
            script: None,
            #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
            remount: None,
        };
        Driver::open(
            setup,
            Backend::Fake(FakeWindow {
                screen: Rc::clone(&self.screen),
                handles: Arc::default(),
            }),
            self.waker.clone(),
            self.outputs.clone(),
            surface,
        )
    }

    /// Describes a new surface of `size` physical pixels at `scale`.
    fn surface(&self, size: (u32, u32), scale: f32) -> SurfaceInfo {
        SurfaceInfo {
            size,
            scale,
            geometry: Geometry::default()
                .with_size(Size::new(size.0 as f32 / scale, size.1 as f32 / scale)),
            output: self.outputs.first().map(|output| output.id),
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
            first_frame_hold: self.hold.map(|hold| self.clock.now() + hold),
        }
    }

    /// Opens a surface of `width` by `height` physical pixels at `scale`.
    pub(crate) fn create(&mut self, driver: &mut Driver, width: u32, height: u32, scale: f32) {
        self.screen.open.set(true);
        let surface = self.surface((width, height), scale);
        self.send(driver, BackendEvent::SurfaceCreated(surface));
    }

    /// Takes the surface away.
    ///
    /// # Panics
    ///
    /// Panics when the driver still holds a presenter afterwards.
    pub(crate) fn lose(&mut self, driver: &mut Driver) {
        driver.event(driver.root(), BackendEvent::SurfaceLost);
        assert_eq!(
            self.screen.presenters.get(),
            0,
            "the presenter goes before the surface does"
        );
        self.screen.open.set(false);
        self.screen.redraw.set(false);
        self.settle(driver);
    }

    /// Hands `event` to `driver` and runs the frames it leads to.
    pub(crate) fn send(&mut self, driver: &mut Driver, event: BackendEvent) {
        self.events.push_back(event);
        self.settle(driver);
    }

    /// Hands `event` of the window that shows `surface` to `driver`, and runs
    /// the frames it leads to.
    pub(crate) fn send_to(&mut self, driver: &mut Driver, surface: SurfaceId, event: BackendEvent) {
        driver.event(surface, event);
        self.settle(driver);
    }

    /// Returns the screen of the window that shows `surface`, one opened after
    /// the first.
    ///
    /// # Panics
    ///
    /// Panics when no such window opened.
    pub(crate) fn screen_of(&self, surface: SurfaceId) -> Rc<Screen> {
        let mut others = self.others.iter();
        let found = others.find(|(other, _)| *other == surface);
        Rc::clone(&found.expect("the window opened").1)
    }

    /// Returns every window with the surface it shows.
    fn windows(&self, driver: &Driver) -> Vec<(SurfaceId, Rc<Screen>)> {
        let first = (driver.root(), Rc::clone(&self.screen));
        std::iter::once(first).chain(self.others.clone()).collect()
    }

    /// Opens or refuses the windows the app asked for, at the size it asked
    /// for.
    fn open_windows(&mut self, driver: &mut Driver) {
        while let Some(wanted) = driver.take_wanted() {
            if self.refuses_windows {
                self.refused.push(wanted.surface);
                driver.refused(
                    wanted.surface,
                    SurfaceError::Refused,
                    &"the test refuses it",
                );
                continue;
            }
            let screen = Rc::new(Screen::default());
            screen.open.set(wanted.attributes.visible);
            screen.refuses.set(self.refuses_presenters);
            self.others.push((wanted.surface, Rc::clone(&screen)));
            let Size { width, height } = wanted.attributes.size;
            let visible = wanted.attributes.visible;
            let info = visible.then(|| self.surface((width as u32, height as u32), 1.0));
            let window = FakeWindow {
                screen,
                handles: Arc::default(),
            };
            driver.opened(wanted, Backend::Fake(window), info);
        }
    }

    /// Runs the loop until it would sleep, and returns until when. A run that
    /// is over gets no further event.
    ///
    /// # Panics
    ///
    /// Panics when the loop never sleeps.
    pub(crate) fn settle(&mut self, driver: &mut Driver) -> Option<Instant> {
        for _ in 0..32 {
            while !driver.closing()
                && let Some(event) = self.events.pop_front()
            {
                driver.event(driver.root(), event);
            }
            while !driver.closing()
                && let Ok(event) = self.posted.try_recv()
            {
                self.wakes += 1;
                driver.service(event);
            }
            self.open_windows(driver);
            for (surface, screen) in self.windows(driver) {
                if !driver.closing() && screen.may_redraw() && screen.redraw.take() {
                    screen.redraws.set(screen.redraws.get() + 1);
                    screen.shows.set(screen.paced.get());
                    driver.event(surface, BackendEvent::Redraw(None));
                    self.clock.advance(self.frame_time);
                }
            }
            self.open_windows(driver);
            if driver.closing() {
                return None;
            }
            let until = driver.turn();
            self.open_windows(driver);
            let mut windows = self.windows(driver).into_iter();
            if driver.closing()
                || !windows.any(|(_, screen)| screen.may_redraw() && screen.redraw.get())
            {
                return until;
            }
        }
        panic!("the loop never sleeps");
    }

    /// Sleeps until `until` or a wake, whichever comes first, and runs what
    /// it woke for. Returns until when the loop sleeps next.
    ///
    /// # Panics
    ///
    /// Panics when nothing wakes a sleep without an end.
    pub(crate) fn sleep(&mut self, driver: &mut Driver, until: Option<Instant>) -> Option<Instant> {
        let event = match until {
            Some(at) => self.posted.try_recv().ok().or_else(|| {
                self.clock
                    .advance(at.saturating_duration_since(self.clock.now()));
                None
            }),
            None => {
                if let Some(asleep) = self.asleep.take() {
                    let _ = asleep.send(());
                }
                let event = self.posted.recv_timeout(PATIENCE);
                Some(event.expect("a sleep without an end needs a wake"))
            }
        };
        if let Some(event) = event {
            self.wakes += 1;
            driver.service(event);
        }
        self.settle(driver)
    }

    /// Lets `span` pass, waking whenever the driver asks to.
    ///
    /// # Panics
    ///
    /// Panics when the driver keeps the loop awake without end.
    pub(crate) fn pass(&mut self, driver: &mut Driver, span: Duration) {
        let end = self.clock.now() + span;
        let mut until = self.settle(driver);
        let mut wakes = 0;
        while let Some(at) = until.filter(|at| *at <= end) {
            until = self.sleep(driver, Some(at));
            wakes += 1;
            assert!(wakes < 10_000, "the loop never sleeps");
        }
        self.clock
            .advance(end.saturating_duration_since(self.clock.now()));
        self.settle(driver);
    }
}
