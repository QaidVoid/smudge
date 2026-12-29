//! A window in memory that shows an app through the public contract for other
//! crates. No window opens.
#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use smudge_core::app::{App, FrameOutput};
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, PixelRect};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_platform::backend::{
    DriverHandle, ExternalEvent, ExternalPresenter, ExternalWindow, Outcome, Setup, SurfaceRequest,
};
use smudge_platform::{PlatformError, WindowOptions};

/// The color of the bars whose widths a [`Shown`] lists.
pub const BAR: Color = Color::rgb(200, 30, 30);

/// How long a test waits for another thread before it fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// One frame the window showed.
#[derive(Debug, PartialEq)]
pub struct Shown {
    /// The extent of the presenter that took it.
    pub size: (u32, u32),
    /// The number of physical pixels per logical pixel.
    pub scale: f32,
    /// Whether it repainted everything.
    pub full: bool,
    /// What it repainted.
    pub damage: Vec<PixelRect>,
    /// The widths of the bars in the frame.
    pub bars: Vec<f32>,
}

/// What the window shows and what was asked of it.
#[derive(Default)]
pub struct Screen {
    /// Whether the window has a surface.
    pub open: Cell<bool>,
    /// Whether the app wants a frame that has not run yet.
    pub redraw: Cell<bool>,
    /// How many presenters exist.
    pub presenters: Cell<usize>,
    /// The damage of every frame a presenter was given, shown or not.
    pub offered: RefCell<Vec<Vec<PixelRect>>>,
    /// The frames the window showed.
    pub shown: RefCell<Vec<Shown>>,
    /// What the next presents answer instead of showing the frame.
    pub answers: RefCell<VecDeque<Outcome>>,
    /// Whether the next presenter cannot be created.
    pub broken: Cell<bool>,
    /// Runs once, inside the next present.
    pub during: RefCell<Option<Box<dyn FnOnce()>>>,
    /// Every request that reached the window, as text.
    pub requests: RefCell<Vec<String>>,
}

struct Window(Rc<Screen>);

impl ExternalWindow for Window {
    fn request(&self, request: SurfaceRequest<'_>) -> bool {
        assert!(self.0.open.get(), "{request:?} needs a surface");
        self.0.requests.borrow_mut().push(format!("{request:?}"));
        true
    }

    fn request_redraw(&self) {
        self.0.redraw.set(self.0.open.get());
    }

    fn presenter(&self, size: (u32, u32)) -> Result<Box<dyn ExternalPresenter>, PlatformError> {
        if self.0.broken.get() {
            return Err(PlatformError::Renderer(String::from("no canvas")));
        }
        self.0.presenters.set(self.0.presenters.get() + 1);
        Ok(Box::new(Presenter {
            size,
            screen: Rc::clone(&self.0),
        }))
    }
}

struct Presenter {
    size: (u32, u32),
    screen: Rc<Screen>,
}

impl ExternalPresenter for Presenter {
    fn present(&mut self, frame: &FrameOutput<'_>, _: Option<&FrameOutput<'_>>) -> Outcome {
        self.screen.offered.borrow_mut().push(frame.damage.to_vec());
        if let Some(during) = self.screen.during.take() {
            during();
        }
        if let Some(answer) = self.screen.answers.borrow_mut().pop_front() {
            return answer;
        }
        if frame.damage.is_empty() {
            return Outcome::Unchanged;
        }
        let bars = frame.list.items().iter().filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect { rect, brush: smudge_core::brush::Brush::Solid(color), .. }) if *color == BAR => {
                Some(rect.width())
            }
            _ => None,
        });
        self.screen.shown.borrow_mut().push(Shown {
            size: self.size,
            scale: frame.scale,
            full: frame.full,
            damage: frame.damage.to_vec(),
            bars: bars.collect(),
        });
        Outcome::Shown
    }

    fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.screen.presenters.set(self.screen.presenters.get() - 1);
    }
}

/// The event loop of the window, which a test turns by hand.
pub struct Loop {
    /// The window's side.
    pub screen: Rc<Screen>,
    /// The app's side.
    pub driver: DriverHandle,
    woken: Receiver<()>,
}

impl Loop {
    /// Starts the app that `build` and `configure` describe, without a surface.
    ///
    /// # Panics
    ///
    /// Panics when the app cannot start.
    pub fn start<E: IntoElement + 'static>(
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Loop {
        Loop::with(WindowOptions::default(), build, configure)
    }

    /// Starts an app like [`Loop::start`] with these options.
    ///
    /// # Panics
    ///
    /// Panics when the app cannot start.
    pub fn with<E: IntoElement + 'static>(
        options: WindowOptions,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Loop {
        let setup = Setup::new(options, build, configure).expect("the options are sound");
        let screen = Rc::new(Screen::default());
        let (wake, woken) = channel();
        let window = Rc::new(Window(Rc::clone(&screen)));
        let driver = DriverHandle::open(setup, window, move || {
            let _ = wake.send(());
        })
        .expect("an app without a surface has nothing to fail");
        Loop {
            screen,
            driver,
            woken,
        }
    }

    /// Opens a surface, and runs the frames it leads to.
    pub fn open(&mut self, width: u32, height: u32, scale: f32) {
        self.screen.open.set(true);
        self.send(ExternalEvent::SurfaceCreated {
            size: (width, height),
            scale,
        });
    }

    /// Takes the surface away.
    ///
    /// # Panics
    ///
    /// Panics when the driver still has a presenter for it.
    pub fn lose(&mut self) {
        self.driver.event(ExternalEvent::SurfaceLost);
        assert_eq!(
            self.screen.presenters.get(),
            0,
            "the presenter goes before the surface does"
        );
        self.screen.open.set(false);
        self.screen.redraw.set(false);
        self.settle();
    }

    /// Hands over `event`, and runs the frames it leads to.
    pub fn send(&mut self, event: ExternalEvent) {
        self.driver.event(event);
        self.settle();
    }

    /// Lets the display refresh once at `time`. Returns whether the app wanted
    /// the frame, which it got then, and when to turn next.
    pub fn refresh(&mut self, time: Instant) -> (bool, Option<Instant>) {
        let wanted = self.screen.redraw.take();
        if wanted {
            self.driver.event(ExternalEvent::Redraw { refreshed: time });
        }
        (wanted, self.driver.turn())
    }

    /// Runs every frame that is asked for, and returns when to turn next.
    ///
    /// # Panics
    ///
    /// Panics when the app keeps asking.
    pub fn settle(&mut self) -> Option<Instant> {
        for _ in 0..32 {
            let until = self.driver.turn();
            if self.driver.closing() || !self.screen.redraw.take() {
                return until;
            }
            let refreshed = Instant::now();
            self.driver.event(ExternalEvent::Redraw { refreshed });
        }
        panic!("the loop never sleeps");
    }

    /// Sleeps until another thread wakes the loop, and turns once. Returns when
    /// to turn next.
    ///
    /// # Panics
    ///
    /// Panics when nothing wakes it for ten seconds.
    pub fn sleep(&mut self) -> Option<Instant> {
        self.woken
            .recv_timeout(PATIENCE)
            .expect("a message wakes the loop");
        self.driver.turn()
    }

    /// Returns how many wakes arrived since the last sleep.
    pub fn wakes(&self) -> usize {
        self.woken.try_iter().count()
    }

    /// Takes the frames that the window showed since the last call.
    pub fn shown(&self) -> Vec<Shown> {
        self.screen.shown.take()
    }
}
