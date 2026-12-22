//! An app on a window that this file provides through the public contract for
//! other crates. No window opens.
#![cfg(not(target_arch = "wasm32"))]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::app::{App, FrameOutput};
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, PixelRect, Size};
use smudge_core::input::InputEvent;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::{channel as messages, timer, window};
use smudge_platform::backend::{
    DriverHandle, ExternalEvent, ExternalPresenter, ExternalWindow, Outcome, Setup, SurfaceRequest,
};
use smudge_platform::{PlatformError, PresentStatsHandle, WindowOptions};

const BAR: Color = Color::rgb(200, 30, 30);

/// How long a test waits for another thread before it fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// One frame the window showed.
#[derive(Debug, PartialEq)]
struct Shown {
    size: (u32, u32),
    scale: f32,
    full: bool,
    damage: Vec<PixelRect>,
    /// The widths of the bars in the frame.
    bars: Vec<f32>,
}

#[derive(Default)]
struct Screen {
    open: Cell<bool>,
    redraw: Cell<bool>,
    presenters: Cell<usize>,
    /// The damage of every frame a presenter was given, shown or not.
    offered: RefCell<Vec<Vec<PixelRect>>>,
    shown: RefCell<Vec<Shown>>,
    /// What the next presents answer instead of showing the frame.
    answers: RefCell<VecDeque<Outcome>>,
    /// Whether the next presenter cannot be created.
    broken: Cell<bool>,
    /// Runs once, inside the next present.
    during: RefCell<Option<Box<dyn FnOnce()>>>,
    requests: RefCell<Vec<String>>,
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
            DisplayItem::Op(PaintOp::FillRect { rect, color, .. }) if *color == BAR => {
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

/// The event loop of a [`Window`], which a test turns by hand.
struct Loop {
    screen: Rc<Screen>,
    driver: DriverHandle,
    woken: Receiver<()>,
}

impl Loop {
    fn start<E: IntoElement + 'static>(
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Loop {
        Loop::with(WindowOptions::default(), build, configure)
    }

    fn with<E: IntoElement + 'static>(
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

    fn open(&mut self, width: u32, height: u32, scale: f32) {
        self.screen.open.set(true);
        self.send(ExternalEvent::SurfaceCreated {
            size: (width, height),
            scale,
        });
    }

    fn lose(&mut self) {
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

    fn send(&mut self, event: ExternalEvent) {
        self.driver.event(event);
        self.settle();
    }

    /// Runs every frame that is asked for, and returns when to turn next.
    fn settle(&mut self) -> Option<Instant> {
        for _ in 0..32 {
            let until = self.driver.turn();
            if self.driver.closing() || !self.screen.redraw.take() {
                return until;
            }
            self.driver.event(ExternalEvent::Redraw);
        }
        panic!("the loop never sleeps");
    }

    fn wait_for_wake(&mut self) {
        self.woken
            .recv_timeout(PATIENCE)
            .expect("a message wakes the loop");
        self.settle();
    }

    fn shown(&self) -> Vec<Shown> {
        self.screen.shown.take()
    }
}

/// A bar that is ten pixels wide for each count.
fn bar(count: &RwSignal<u32>) -> impl IntoElement + 'static + use<> {
    let count = count.clone();
    panel().child(
        panel()
            .width(move || px(10.0 * count.get() as f32))
            .height(px(20.0))
            .background(BAR),
    )
}

fn whole(width: u32, height: u32) -> Vec<PixelRect> {
    vec![PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }]
}

#[test]
fn the_app_keeps_its_state_while_the_surface_goes_and_comes() {
    let count = RwSignal::new(1);
    let mut run = Loop::start(
        {
            let count = count.clone();
            move || bar(&count)
        },
        |_| {},
    );
    run.settle();
    assert_eq!(run.shown(), [], "there is nothing to draw on yet");

    run.open(420, 210, 2.625);
    let first = run.shown();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].size, (420, 210));
    assert_eq!(first[0].scale, 2.625);
    assert_eq!(first[0].damage, whole(420, 210));
    assert_eq!(first[0].bars, [10.0]);

    run.lose();
    count.set(3);
    run.settle();
    assert_eq!(run.shown(), [], "a lost surface shows nothing");

    run.open(210, 420, 2.625);
    let back = run.shown();
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].damage, whole(210, 420));
    assert_eq!(back[0].bars, [30.0]);
}

#[test]
fn a_new_size_reaches_the_presenter_before_the_frame_drawn_for_it() {
    let count = RwSignal::new(1);
    let mut run = Loop::start(move || bar(&count), |_| {});
    run.open(100, 50, 1.0);
    run.shown();
    run.send(ExternalEvent::Configured {
        size: (50, 100),
        scale: 2.0,
    });
    let turned = run.shown();
    assert_eq!(turned.len(), 1);
    assert_eq!(turned[0].size, (50, 100));
    assert_eq!(turned[0].scale, 2.0);
    assert_eq!(turned[0].damage, whole(50, 100));
}

#[test]
fn a_redraw_that_changes_nothing_is_offered_and_not_shown() {
    let stats = PresentStatsHandle::new();
    let options = WindowOptions {
        stats: Some(stats.clone()),
        ..WindowOptions::default()
    };
    let count = RwSignal::new(1);
    let mut run = Loop::with(options, move || bar(&count), |_| {});
    run.open(100, 50, 1.0);
    assert_eq!(run.shown().len(), 1);
    assert_eq!(stats.get().renderer, "external");
    assert_eq!(stats.raster_pixels(), None, "nobody counted them");
    run.screen.offered.take();
    run.send(ExternalEvent::Redraw);
    assert_eq!(run.screen.offered.take(), [[]], "one frame without damage");
    assert_eq!(run.shown(), []);
}

#[test]
fn a_frame_asked_for_during_a_frame_follows_it() {
    let count = RwSignal::new(1);
    let ticking = count.clone();
    let mut run = Loop::start(
        move || bar(&count),
        move |app| app.set_tick(move |_| ticking.update(|count| *count += 1)),
    );
    run.screen.open.set(true);
    run.driver.event(ExternalEvent::SurfaceCreated {
        size: (100, 50),
        scale: 1.0,
    });
    for width in [20.0, 30.0, 40.0] {
        run.driver.turn();
        assert!(run.screen.redraw.take(), "a tick keeps the frames coming");
        run.driver.event(ExternalEvent::Redraw);
        let shown = run.shown();
        assert_eq!(shown.len(), 1, "one redraw is one frame");
        assert_eq!(shown[0].bars, [width]);
    }
}

#[test]
fn a_signal_written_during_a_present_brings_the_next_frame_by_itself() {
    let count = RwSignal::new(1);
    let mut run = Loop::start(
        {
            let count = count.clone();
            move || bar(&count)
        },
        |_| {},
    );
    run.open(100, 50, 1.0);
    run.shown();
    let write = count.clone();
    run.screen
        .during
        .replace(Some(Box::new(move || write.set(3))));
    count.set(2);
    assert!(run.screen.redraw.take());
    run.driver.event(ExternalEvent::Redraw);
    assert!(run.screen.redraw.take(), "the write asked for a frame");
    run.driver.event(ExternalEvent::Redraw);
    let bars: Vec<_> = run.shown().into_iter().map(|frame| frame.bars).collect();
    assert_eq!(bars, [[20.0], [30.0]]);
}

#[test]
fn a_signal_written_between_two_calls_asks_the_window_at_once() {
    let count = RwSignal::new(1);
    let mut run = Loop::start(
        {
            let count = count.clone();
            move || bar(&count)
        },
        |_| {},
    );
    run.open(100, 50, 1.0);
    run.shown();
    assert_eq!(run.settle(), None, "the app is idle");
    count.set(2);
    assert!(run.screen.redraw.get(), "no call of the handle ran since");
    run.settle();
    assert_eq!(run.shown()[0].bars, [20.0]);
}

#[test]
fn a_missed_frame_comes_again_whole_without_a_change_of_the_app() {
    let count = RwSignal::new(1);
    let mut run = Loop::start(
        {
            let count = count.clone();
            move || bar(&count)
        },
        |_| {},
    );
    run.open(100, 50, 1.0);
    run.shown();
    run.screen.answers.replace([Outcome::Missed; 2].into());
    count.set(2);
    let mut until = run.settle();
    while run.screen.shown.borrow().is_empty() {
        let next = until.expect("a window that owes a frame says when to turn");
        thread::sleep(next.saturating_duration_since(Instant::now()));
        until = run.settle();
    }
    let shown = run.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].bars, [20.0]);
    assert_eq!((shown[0].full, &shown[0].damage), (true, &whole(100, 50)));
    assert_eq!(run.settle(), None, "the window owes nothing anymore");
}

#[test]
fn a_surface_that_is_gone_at_a_present_is_let_go_of() {
    let count = RwSignal::new(1);
    let mut run = Loop::start(
        {
            let count = count.clone();
            move || bar(&count)
        },
        |_| {},
    );
    run.open(100, 50, 1.0);
    run.shown();
    run.screen.answers.replace([Outcome::SurfaceLost].into());
    count.set(2);
    run.settle();
    assert_eq!(run.screen.presenters.get(), 0);
    assert!(!run.driver.closing());
    run.lose();
    run.open(100, 50, 1.0);
    assert_eq!(run.shown()[0].bars, [20.0]);
}

#[test]
fn a_presenter_that_cannot_be_created_ends_the_run_and_asks_for_nothing() {
    let mut run = Loop::start(panel, |_| {});
    run.screen.broken.set(true);
    run.open(100, 50, 1.0);
    assert!(run.driver.closing());
    assert_eq!(run.screen.requests.take(), [""; 0]);
    assert!(matches!(
        run.driver.finish(),
        Err(PlatformError::Renderer(_))
    ));
}

#[test]
fn a_run_with_a_frame_limit_closes_after_as_many_frames() {
    let options = WindowOptions {
        frame_limit: Some(3),
        ..WindowOptions::default()
    };
    let mut run = Loop::with(options, panel, |_| {});
    run.open(100, 50, 1.0);
    assert!(run.driver.closing());
    assert_eq!(run.shown().len(), 3);
}

#[test]
fn a_message_from_another_thread_wakes_the_loop_with_and_without_a_surface() {
    let count = RwSignal::new(1);
    let (hand, sender) = channel();
    let received = count.clone();
    let mut run = Loop::start(
        {
            let count = count.clone();
            move || bar(&count)
        },
        move |_| {
            let _ = hand.send(messages::channel(move |value| received.set(value)));
        },
    );
    let sender = sender.recv().expect("the app was set up");
    let send = |value| {
        let sender = sender.clone();
        thread::spawn(move || sender.send(value).is_ok())
    };

    let sent = send(2);
    run.wait_for_wake();
    assert!(sent.join().expect("the thread sends"));
    assert_eq!(count.get(), 2);

    run.open(100, 50, 1.0);
    run.shown();
    let sent = send(5);
    run.wait_for_wake();
    assert!(sent.join().expect("the thread sends"));
    assert_eq!(run.shown()[0].bars, [50.0]);
}

#[test]
fn a_timer_names_the_next_turn_and_runs_at_it() {
    let count = RwSignal::new(1);
    let timed = count.clone();
    let wait = Duration::from_millis(5);
    let mut run = Loop::start(
        move || bar(&count),
        move |_| timer::after(wait, move || timed.set(4)),
    );
    run.open(100, 50, 1.0);
    if let Some(until) = run.settle() {
        thread::sleep(until.saturating_duration_since(Instant::now()));
    }
    assert_eq!(run.settle(), None, "nothing is left to wait for");
    let shown = run.shown();
    assert_eq!(shown.last().expect("a frame").bars, [40.0]);
}

#[test]
fn timers_wait_for_the_surface_while_messages_and_a_close_do_not() {
    let count = RwSignal::new(1);
    let ticks = Rc::new(Cell::new(0));
    let (hand, sender) = channel();
    let (timed, ticked) = (count.clone(), Rc::clone(&ticks));
    let mut run = Loop::start(
        move || bar(&count),
        move |_| {
            timer::after(Duration::ZERO, move || {
                ticked.set(ticked.get() + 1);
                timed.set(4);
            });
            let _ = hand.send(messages::channel(|()| window::close()));
        },
    );
    let sender = sender.recv().expect("the app was set up");
    assert_eq!(run.settle(), None, "there is nothing to wake up for");
    assert_eq!(ticks.get(), 0);
    run.open(100, 50, 1.0);
    assert_eq!(ticks.get(), 1);
    assert_eq!(
        run.shown()[0].bars,
        [40.0],
        "the timer ran before the frame"
    );

    run.lose();
    let sent = thread::spawn(move || sender.send(()).is_ok());
    run.wait_for_wake();
    assert!(sent.join().expect("the thread sends"));
    assert!(run.driver.closing());
}

#[test]
fn a_size_the_app_cannot_use_shows_nothing_and_one_too_early_changes_nothing() {
    let size = Rc::new(Cell::new(Size::default()));
    let seen = Rc::clone(&size);
    let (hand, sender) = channel();
    let mut run = Loop::start(panel, move |_| {
        let _ = hand.send(messages::channel(move |()| seen.set(window::size())));
    });
    let sender = sender.recv().expect("the app was set up");
    let configured = |size, scale| ExternalEvent::Configured { size, scale };
    run.send(configured((200, 80), 1.0));
    assert!(sender.send(()).is_ok());
    run.settle();
    assert_eq!(size.get(), WindowOptions::default().size);

    run.open(100, 50, 1.0);
    run.shown();
    for (size, scale) in [
        ((16_777_217, 1), 1.0),
        ((1, u32::MAX), 1.0),
        ((100, 50), 0.0),
        ((100, 50), f32::NAN),
        ((100, 50), f32::MIN_POSITIVE),
        ((0, 50), 1.0),
    ] {
        run.send(configured(size, scale));
        run.send(ExternalEvent::Redraw);
        assert_eq!(run.shown(), [], "{size:?} at {scale}");
        run.send(configured((60, 40), 2.0));
        assert_eq!(run.shown()[0].size, (60, 40), "after {size:?} at {scale}");
    }
    run.lose();
    run.open(u32::MAX, u32::MAX, f32::INFINITY);
    assert_eq!(run.shown(), []);
}

#[test]
fn requests_and_input_pass_between_the_app_and_the_window() {
    let wide = || px(if window::focused() { 20.0 } else { 10.0 });
    let mut run = Loop::start(
        move || panel().child(panel().width(wide).height(px(20.0)).background(BAR)),
        |_| window::set_title("Count"),
    );
    run.open(100, 50, 1.0);
    let title = String::from("Title(\"Count\")");
    assert!(run.screen.requests.borrow().contains(&title));
    run.settle();
    let shown = run.shown();
    assert_eq!(
        shown.last().expect("a frame").bars,
        [20.0],
        "a new surface has the focus"
    );
    run.send(ExternalEvent::Input(vec![InputEvent::WindowFocus(false)]));
    assert_eq!(run.shown()[0].bars, [10.0]);
}

#[test]
fn the_window_and_the_app_can_each_end_the_run_once() {
    let ended = Rc::new(Cell::new(0));
    let start = |close: bool| {
        let ended = Rc::clone(&ended);
        let count = RwSignal::new(1);
        let mut run = Loop::start(
            move || bar(&count),
            move |_| {
                Owner::on_cleanup(move || ended.set(ended.get() + 1));
                if close {
                    timer::after(Duration::ZERO, window::close);
                }
            },
        );
        run.open(100, 50, 1.0);
        run
    };

    let mut closed = start(false);
    assert!(!closed.driver.closing());
    closed.driver.event(ExternalEvent::Closed);
    assert!(closed.driver.closing());
    assert_eq!(closed.driver.turn(), None);
    assert_eq!(ended.get(), 0);
    closed.driver.finish().expect("nothing failed");
    assert_eq!(ended.get(), 1);

    let closes = start(true);
    assert!(closes.driver.closing(), "the app closed itself");
    closes.driver.finish().expect("nothing failed");
    assert_eq!(ended.get(), 2);
}

#[test]
fn a_translucent_clear_color_stops_the_app_before_it_starts() {
    let options = WindowOptions {
        clear_color: Color::rgba(0, 0, 0, 100).into(),
        size: Size {
            width: 10.0,
            height: 10.0,
        },
        ..WindowOptions::default()
    };
    let refused = Setup::new(options, panel, |_| {});
    assert!(matches!(refused, Err(PlatformError::ClearColor)));
}
