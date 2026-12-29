use std::any::Any;
use std::cell::{Cell, RefCell};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::channel::{UiSender, channel};
use smudge_core::element::{Element, IntoElement, Layer, Placement, show};
use smudge_core::geometry::{Color, Corners, Point};
use smudge_core::image::Image;
use smudge_core::paint::PaintOp;
use smudge_core::path::{Path, PathPaint};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Direction, Edges, WritingDirection, pct, px};
use smudge_core::text::{TextRole, TextScale, text_scale};
use smudge_core::timer;
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_core::window::{
    self, Activity, BackEdge, Capability, SurfaceError, SurfaceState, WindowAttributes,
};
use smudge_platform::{PlatformError, WindowOptions};
use smudge_text::label;

use super::{ExternalEvent, Host, describe_panic, ring};
use crate::bitmaps::Pixels;
use crate::motion::Motion;
use crate::{run, wire};

const BAR: Color = Color::rgb(200, 30, 30);

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn log(text: &str) {
    LOG.with_borrow_mut(|log| log.push(String::from(text)));
}

impl Host {
    /// What the last answer asked Java for.
    pub(crate) fn requests(&self) -> i32 {
        header(self, wire::REQUESTS)
    }

    /// The integers that Java copies.
    pub(crate) fn integers(&self) -> Vec<i32> {
        let encoder = self.canvas.encoder.borrow();
        encoder.ints().iter().map(|int| int.get()).collect()
    }

    /// Whether the app asked for a call since the last one.
    pub(crate) fn is_woken(&self) -> bool {
        matches!((&self.woken).read(&mut [0]), Ok(read) if read > 0)
    }
}

/// What the app under test does besides drawing its bar.
#[derive(Clone, Copy, PartialEq)]
enum Acts {
    Never,
    /// Counts in every frame.
    EachFrame,
    /// Wants every frame and changes nothing in it.
    Idles,
    /// Counts after this time.
    After(Duration),
    /// Closes its window after this time.
    Closes(Duration),
}

/// What outlives the app.
#[derive(Clone, Default)]
struct Life {
    started: Rc<Cell<u32>>,
    ended: Rc<Cell<u32>>,
    count: Rc<RefCell<Option<RwSignal<u32>>>>,
    sender: Rc<RefCell<Option<UiSender<u32>>>>,
}

/// The phone, which calls the host as the activity and the view do.
struct Phone {
    host: Host,
    life: Life,
}

impl Phone {
    /// A phone whose app shows a bar that is ten logical pixels wide for each
    /// count, beginning at one.
    fn new(acts: Acts) -> Phone {
        let life = Life::default();
        let main = {
            let life = life.clone();
            move || start(&life, acts).expect("the options are sound")
        };
        Phone {
            host: Host::new(main, log).expect("a pair of sockets"),
            life,
        }
    }

    /// Shows the app in the new view `view`.
    fn show(&mut self, view: i32, size: (i32, i32)) {
        self.host.create(view, 0, 0, 2.0);
        self.host.started(view);
        self.host.resized(view, size.0, size.1, 2.0);
    }

    /// Runs a refresh of the display, and returns whether it asked to draw.
    fn refresh(&mut self, view: i32) -> bool {
        self.host.frame(view, 0);
        self.asks(wire::PICTURE)
    }

    fn header(&self, place: usize) -> i32 {
        header(&self.host, place)
    }

    fn asks(&self, request: i32) -> bool {
        self.header(wire::REQUESTS) & request != 0
    }

    /// Everything Java copies.
    fn streams(&self) -> (Vec<i32>, Vec<f32>) {
        let encoder = self.host.canvas.encoder.borrow();
        let ints = encoder.ints()[wire::HEADER..].iter();
        let floats = encoder.floats().iter();
        (
            ints.map(Cell::get).collect(),
            floats.map(Cell::get).collect(),
        )
    }

    /// The width of the bar in the last picture, in physical pixels.
    fn bar(&self) -> f32 {
        let color = i32::from_be_bytes([BAR.a, BAR.r, BAR.g, BAR.b]);
        let (ints, floats) = self.streams();
        let end = self.header(wire::INTS) as usize - wire::HEADER;
        let place = ints[..end]
            .windows(2)
            .position(|pair| pair == [wire::RECT, color]);
        assert!(place.is_some(), "the picture has the bar");
        let end = self.header(wire::FLOATS) as usize;
        floats[end - 2] - floats[end - 4]
    }

    fn count(&self, count: u32) {
        let signal = self.life.count.borrow();
        signal.as_ref().expect("the app has started").set(count);
    }
}

fn header(host: &Host, place: usize) -> i32 {
    host.canvas.encoder.borrow().ints()[place].get()
}

fn start(life: &Life, acts: Acts) -> Result<(), PlatformError> {
    let count = RwSignal::new(1);
    life.started.set(life.started.get() + 1);
    life.count.replace(Some(count.clone()));
    let (ended, sender) = (Rc::clone(&life.ended), Rc::clone(&life.sender));
    let (drawn, received, counted) = (count.clone(), count.clone(), count);
    run::run_with(
        WindowOptions::default(),
        move || {
            let width = move || px(10.0 * drawn.get() as f32);
            panel().child(panel().width(width).height(px(20.0)).background(BAR))
        },
        move |app| {
            Owner::on_cleanup(move || ended.set(ended.get() + 1));
            sender.replace(Some(channel(move |count| received.set(count))));
            match acts {
                Acts::Never => {}
                Acts::EachFrame => app.set_tick(move |_| counted.update(|count| *count += 1)),
                Acts::Idles => app.set_tick(|_| {}),
                Acts::After(time) => {
                    timer::after(time, move || counted.update(|count| *count += 1));
                }
                Acts::Closes(time) => {
                    timer::after(time, window::close);
                }
            }
        },
    )
}

#[test]
fn a_view_draws_once_it_has_started_and_has_a_size() {
    let mut phone = Phone::new(Acts::Never);
    phone.host.create(1, 0, 0, 2.0);
    assert!(!phone.asks(wire::FRAME));
    phone.host.resized(1, 200, 100, 2.0);
    assert!(
        !phone.asks(wire::FRAME),
        "its activity is not on the screen"
    );
    phone.host.started(1);
    assert!(phone.asks(wire::FRAME));
    assert!(phone.refresh(1));
    assert_eq!(phone.bar(), 20.0);
    assert_eq!(phone.header(wire::WIDTH), 200);
    assert_eq!(phone.header(wire::HEIGHT), 100);
}

#[test]
fn a_refresh_that_changes_nothing_asks_for_no_drawing_and_keeps_the_picture() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    assert!(phone.refresh(1));
    let picture = phone.streams();
    for _ in 0..3 {
        assert!(!phone.refresh(1));
        assert!(!phone.asks(wire::FRAME));
        assert_eq!(phone.streams(), picture);
    }
}

#[test]
fn a_change_of_one_bar_damages_the_whole_view_and_none_nothing() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (400, 100));
    phone.refresh(1);
    phone.count(2);
    assert!(phone.refresh(1));
    let app = phone.host.app.as_mut().expect("the app has started").app();
    assert_eq!(app.stats().damage_pixels, 400 * 100);
    assert!(!phone.refresh(1));
}

#[test]
fn an_app_that_wants_every_frame_draws_only_what_changed() {
    let mut phone = Phone::new(Acts::Idles);
    phone.show(1, (200, 100));
    assert!(phone.refresh(1));
    for _ in 0..3 {
        assert!(phone.asks(wire::FRAME));
        assert!(!phone.refresh(1));
    }
}

#[test]
fn java_reads_the_whole_picture_and_learns_when_its_memory_moved() {
    let crowd = || {
        run::run(WindowOptions::default(), || {
            let bars = (0..2000).map(|_| {
                panel()
                    .width(px(10.0))
                    .height(px(10.0))
                    .absolute()
                    .background(BAR)
                    .into_any()
            });
            panel().children(bars)
        })
        .expect("the options are sound");
    };
    let mut host = Host::new(crowd, log).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    let before = (host.started(1), host.ints(), host.floats());
    let after = (host.frame(1, 0), host.ints(), host.floats());
    assert_ne!(after.0, before.0);
    assert!(header(&host, wire::INTS) > before.1.1 as i32);
    assert!(after.1.1 as i32 >= header(&host, wire::INTS));
    assert!(after.2.1 as i32 >= header(&host, wire::FLOATS));
    let again = (host.frame(1, 0), host.ints(), host.floats());
    assert_eq!(again, after);
}

#[test]
fn a_further_window_fails_with_the_reason() {
    let opened = Rc::new(RefCell::new(None));
    let kept = Rc::clone(&opened);
    let main = move || {
        let kept = Rc::clone(&kept);
        run::run_with(WindowOptions::default(), panel, move |_| {
            let further = window::open(WindowAttributes::new(), panel);
            kept.replace(Some((
                further,
                window::supports(Capability::SeveralWindows),
                window::supports(Capability::InputMethod),
            )));
        })
        .expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    let (further, supported, composes) = opened.take().expect("the setup ran");
    let missing = SurfaceError::Unsupported(Capability::SeveralWindows);
    assert_eq!(further.state(), SurfaceState::Failed(missing));
    assert!(!supported);
    assert!(composes, "the keyboard on the screen is an input method");
}

#[test]
fn an_app_whose_first_window_never_shows_does_not_start() {
    let hidden = || {
        let options = WindowAttributes::new().visible(false);
        run::run(options, panel).expect("the options are sound");
    };
    let mut host = Host::new(hidden, log).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    let said = LOG.take();
    assert!(
        said.iter().any(|text| text.contains("hiding a window")),
        "{said:?}"
    );
}

#[test]
fn a_strip_of_glyphs_comes_with_its_pixels_once_and_outlives_the_surface() {
    let text = || {
        run::run(WindowOptions::default(), || label("Hello")).expect("the options are sound");
    };
    let mut host = Host::new(text, log).expect("a pair of sockets");
    let changes = |host: &Host| {
        let encoder = host.canvas.encoder.borrow();
        let ints: Vec<_> = encoder.ints().iter().map(Cell::get).collect();
        ints[ints[wire::BITMAPS] as usize..ints[wire::INTS] as usize].to_vec()
    };
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.frame(1, 0);
    let first = changes(&host);
    assert_eq!(first, [wire::BITMAP, 0, 512, 64, 0]);
    assert_eq!(host.bitmap(0).1, 512 * 64);
    assert_eq!(host.bitmap(7).1, 0);
    host.stopped(1);
    host.started(1);
    host.frame(1, 0);
    assert_eq!(changes(&host), []);
}

/// Everything the last picture consists of: both streams, and the pixels of
/// every bitmap that comes with it.
fn picture(host: &Host) -> (Vec<i32>, Vec<f32>, Vec<Vec<u8>>) {
    let encoder = host.canvas.encoder.borrow();
    let numbers = |place: usize| encoder.ints()[place].get() as usize;
    let ints = encoder.ints()[wire::HEADER..numbers(wire::INTS)].iter();
    let floats = encoder.floats()[..numbers(wire::FLOATS)].iter();
    let bitmaps = (0..).map(|number| encoder.bitmap(number));
    let pixels = bitmaps
        .map_while(|pixels| pixels)
        .map(|pixels| match pixels {
            Pixels::Own(pixels) => pixels.iter().map(Cell::get).collect(),
            Pixels::Image(image) => image.pixels().to_vec(),
        });
    (
        ints.map(Cell::get).collect(),
        floats.map(Cell::get).collect(),
        pixels.collect(),
    )
}

/// Draws an image, a shadow and a path.
struct Drawing;

impl Widget for Drawing {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let image = Image::from_premultiplied_rgba(2, 1, vec![90; 8]);
        let color = Color::BLACK;
        let circle = Path::circle(Point { x: 20.0, y: 20.0 }, 8.0);
        out.push(PaintOp::Image {
            rect: cx.rect,
            radius: Corners::ZERO,
            image: image.expect("a whole image"),
            tint: None,
        });
        out.push(PaintOp::Shadow {
            rect: cx.rect,
            radius: 2.0,
            blur: 6.0,
            color,
        });
        out.push(PaintOp::Path(Arc::new(PathPaint::filled(circle, color))));
    }
}

#[test]
fn a_new_or_trimmed_view_gets_the_whole_picture_again() {
    let text = || {
        let text = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let build = move || {
            let drawing = Element::new(Drawing).width(px(40.0)).height(px(40.0));
            panel()
                .direction(Direction::Column)
                .child(drawing)
                .child(label(text).font_size(90.0))
        };
        run::run(WindowOptions::default(), build).expect("the options are sound");
    };
    let mut host = Host::new(text, log).expect("a pair of sockets");
    let mut show = |view| {
        host.create(view, 1200, 2000, 2.0);
        host.started(view);
        host.frame(view, 0);
        let bitmaps = picture(&host).2;
        let [shown, again] = [(); 2].map(|()| {
            host.stopped(view);
            host.trim();
            host.started(view);
            host.frame(view, 0);
            picture(&host)
        });
        assert!(shown.2 == bitmaps, "a trimmed view has all bitmaps");
        assert!(shown == again, "a trimmed view draws the same");
        host.destroyed(view, false);
        shown
    };
    let first = show(1);
    assert!(first.2.len() > 4, "{} bitmaps", first.2.len());
    assert!(first.0.contains(&wire::PATH));
    assert!(first == show(2), "the second view draws something else");
}

#[test]
fn pictures_are_counted_from_the_first_one_of_a_new_or_trimmed_view() {
    let mut phone = Phone::new(Acts::EachFrame);
    for view in 1..=2 {
        phone.show(view, (400, 100));
        for count in 1..=3 {
            assert!(phone.refresh(view));
            assert_eq!(phone.header(wire::COUNT), count);
        }
        phone.host.stopped(view);
        phone.host.started(view);
        assert!(phone.refresh(view));
        assert_eq!(phone.header(wire::COUNT), 4, "a stop alone lets nothing go");
        phone.host.stopped(view);
        phone.host.trim();
        phone.host.started(view);
        assert!(phone.refresh(view));
        assert_eq!(phone.header(wire::COUNT), 1);
    }
}

#[test]
fn a_size_that_changes_before_the_first_frame_is_the_one_drawn() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.host.resized(1, 100, 200, 3.0);
    assert!(phone.refresh(1));
    assert_eq!(phone.header(wire::WIDTH), 100);
    assert_eq!(phone.header(wire::HEIGHT), 200);
    assert_eq!(phone.bar(), 30.0);
}

#[test]
fn a_frame_that_changes_the_app_asks_for_the_next_one() {
    let mut phone = Phone::new(Acts::EachFrame);
    phone.show(1, (400, 100));
    for count in 2..6 {
        assert!(phone.asks(wire::FRAME));
        assert!(phone.refresh(1));
        assert_eq!(phone.bar(), 20.0 * count as f32, "one refresh is one frame");
    }
}

/// A box that animates for ever and notes the time of each paint.
struct Stopwatch(Rc<RefCell<Vec<Duration>>>);

impl Widget for Stopwatch {
    fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        self.0.borrow_mut().push(Duration::from_secs_f64(cx.now));
    }

    fn animating(&self, _cx: &PaintCx<'_>) -> bool {
        true
    }
}

#[test]
fn a_frame_counts_as_the_one_at_the_refresh_that_brought_it() {
    let (ticks, paints) = (Rc::default(), Rc::default());
    let (ticked, painted) = (Rc::clone(&ticks), Rc::clone(&paints));
    let main = move || {
        let (ticked, painted): (Rc<RefCell<Vec<Instant>>>, _) =
            (Rc::clone(&ticked), Rc::clone(&painted));
        run::run_with(
            WindowOptions::default(),
            move || {
                Element::new(Stopwatch(painted))
                    .width(px(50.0))
                    .height(px(20.0))
            },
            move |app| app.set_tick(move |now| ticked.borrow_mut().push(now)),
        )
        .expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    let (before, zero) = (Instant::now(), -7_000_000_000);
    host.wakes(zero).expect("a descriptor");
    let after = Instant::now();
    host.create(1, 200, 100, 2.0);
    host.started(1);
    let step = Duration::from_millis(8);
    let first = after.elapsed() + step;
    for refresh in 0..3 {
        let time = first + refresh * step;
        thread::sleep(2 * step);
        host.frame(1, zero + time.as_nanos() as i64);
    }
    host.frame(1, i64::MAX);
    let (ticks, paints) = (ticks.borrow(), paints.borrow());
    assert!(before + first <= ticks[0] && ticks[0] <= after + first);
    let steps = [paints[1] - paints[0], paints[2] - paints[1]];
    assert!(
        steps.iter().all(|even| even.abs_diff(step).as_micros() < 1),
        "{steps:?}"
    );
    assert!(ticks[3] <= Instant::now(), "no frame is ahead of the clock");
}

#[test]
fn a_clock_that_was_read_too_late_is_set_right_by_the_first_refresh() {
    let times = Rc::new(RefCell::new(Vec::new()));
    let noted = Rc::clone(&times);
    let main = move || {
        let noted = Rc::clone(&noted);
        run::run_with(WindowOptions::default(), panel, move |app| {
            app.set_tick(move |now| noted.borrow_mut().push(now));
        })
        .expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    let zero = Instant::now();
    let nanoseconds = |moment: Instant| (moment - zero).as_nanos() as i64;
    let held = Duration::from_millis(50);
    thread::sleep(held);
    host.wakes(0).expect("a descriptor");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    let first = Instant::now();
    host.frame(1, nanoseconds(first));
    let call = first.elapsed();
    let second = first + Duration::from_millis(8);
    thread::sleep(2 * held);
    host.frame(1, nanoseconds(second));
    let late = times.borrow()[1] - second;
    assert!(late <= call, "the second frame counts {late:?} too late");
}

#[test]
fn an_event_from_the_future_leaves_the_clock_as_it_is() {
    let paints = Rc::default();
    let painted = Rc::clone(&paints);
    let main = move || {
        let painted = Rc::clone(&painted);
        let view = move || {
            Element::new(Stopwatch(painted))
                .width(px(50.0))
                .height(px(20.0))
        };
        run::run(WindowOptions::default(), view).expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    let zero = Instant::now();
    let nanoseconds = |moment: Instant| (moment - zero).as_nanos() as i64;
    host.wakes(nanoseconds(Instant::now()))
        .expect("a descriptor");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    let refresh = |host: &mut Host| {
        thread::sleep(Duration::from_millis(5));
        let now = Instant::now();
        host.frame(1, nanoseconds(now));
        now
    };
    let first = refresh(&mut host);
    host.motion(
        1,
        Motion {
            action: wire::DOWN,
            which: 0,
            buttons: 0,
            who: &[0, 1],
            times: &[nanoseconds(Instant::now()) + 400_000_000],
            axes: &[10.0, 10.0, 0.5, 0.0, 0.0],
        },
    );
    let second = refresh(&mut host);
    let paints: &RefCell<Vec<Duration>> = &paints;
    let moved = paints.borrow()[1] - paints.borrow()[0];
    let apart = moved.abs_diff(second - first);
    assert!(
        apart < Duration::from_millis(1),
        "the time is off by {apart:?}"
    );
}

#[test]
fn an_app_that_is_paused_draws_a_change_and_asks_for_no_other_frame() {
    let mut phone = Phone::new(Acts::EachFrame);
    phone.show(1, (400, 100));
    phone.refresh(1);
    phone.host.paused(1, true);
    phone.refresh(1);
    assert!(!phone.asks(wire::FRAME));
    phone.count(1);
    phone.host.woke();
    assert!(phone.refresh(1));
    assert!(!phone.asks(wire::FRAME));
    phone.host.paused(1, false);
    assert!(phone.asks(wire::FRAME));
}

#[test]
fn a_new_view_is_not_paused_when_the_old_one_was() {
    let mut phone = Phone::new(Acts::EachFrame);
    phone.show(1, (400, 100));
    phone.host.paused(1, true);
    phone.host.stopped(1);
    phone.show(2, (400, 100));
    phone.refresh(2);
    assert!(phone.asks(wire::FRAME));
}

#[test]
fn an_app_that_moves_to_another_view_is_stopped_between_and_not_active() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let noted = Rc::clone(&seen);
    let main = move || {
        let noted = Rc::clone(&noted);
        run::run_with(WindowOptions::default(), panel, move |_| {
            RenderEffect::new(move || noted.borrow_mut().push(window::activity()));
        })
        .expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.paused(1, true);
    host.create(2, 200, 100, 2.0);
    host.started(2);
    let expected = [
        Activity::Active,
        Activity::Paused,
        Activity::Stopped,
        Activity::Active,
    ];
    assert_eq!(*seen.borrow(), expected);
}

#[test]
fn a_window_that_a_person_resizes_lays_the_app_out_anew_and_keeps_it() {
    const HALF: Color = Color::rgb(10, 20, 30);
    let started = Rc::new(Cell::new(0));
    let builds = Rc::clone(&started);
    let main = move || {
        builds.set(builds.get() + 1);
        let view = || {
            let half = panel().width(pct(50.0)).height(pct(100.0)).background(HALF);
            panel()
                .width(pct(100.0))
                .height(pct(100.0))
                .direction(Direction::Row)
                .child(panel().width(pct(50.0)))
                .child(half)
        };
        run::run(WindowOptions::default(), view).expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    host.create(1, 2560, 1600, 2.0);
    host.started(1);
    let color = i32::from_be_bytes([HALF.a, HALF.r, HALF.g, HALF.b]);
    let whole = [(2560, 1600), (1280, 1600), (440, 440), (440, 1600)];
    for (width, height) in whole.into_iter().chain([(2560, 440), (2560, 1600)]) {
        host.resized(1, width, height, 2.0);
        assert_eq!(host.requests() & wire::FINISH, 0);
        host.frame(1, 0);
        let ints = host.integers();
        assert_eq!([ints[wire::WIDTH], ints[wire::HEIGHT]], [width, height]);
        let encoder = host.canvas.encoder.borrow();
        let end = ints[wire::FLOATS] as usize;
        let edges: Vec<_> = encoder.floats()[end - 4..end]
            .iter()
            .map(Cell::get)
            .collect();
        assert!(ints.windows(2).any(|pair| pair == [wire::RECT, color]));
        let (width, height) = (width as f32, height as f32);
        assert_eq!(edges, [(width / 2.0).round(), 0.0, width, height]);
    }
    assert_eq!(started.get(), 1, "the app began once");
}

#[test]
fn a_new_density_and_its_new_size_cost_one_frame() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    phone.host.resized(1, 200, 100, 3.0);
    phone.host.resized(1, 300, 150, 3.0);
    assert!(phone.refresh(1));
    assert_eq!(phone.bar(), 30.0);
    assert!(!phone.asks(wire::FRAME));
}

#[test]
fn a_hidden_app_gives_its_memory_back_and_draws_again_at_the_return() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    let picture = phone.streams();
    let shown = phone.host.trim();
    assert_eq!(phone.streams(), picture, "the view still shows it");
    phone.host.stopped(1);
    assert_ne!(phone.host.trim(), shown, "Java has to drop its pointers");
    assert_eq!(phone.header(wire::INTS), wire::HEADER as i32);
    phone.host.started(1);
    assert!(phone.refresh(1));
    assert_eq!(phone.bar(), 20.0);
}

#[test]
fn an_old_view_that_ends_late_changes_nothing() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    phone.count(3);
    phone.host.stopped(1);
    phone.show(2, (100, 200));
    assert!(phone.refresh(2));
    assert_eq!(phone.bar(), 60.0, "the app kept its state");
    let picture = phone.streams();

    phone.count(4);
    phone.host.woke();
    assert!(!phone.refresh(1));
    phone.host.resized(1, 50, 50, 1.0);
    phone.host.stopped(1);
    phone.host.started(1);
    phone.host.destroyed(1, true);
    assert_eq!(phone.streams(), picture);
    assert!(!phone.asks(wire::FINISH));
    assert!(
        phone.asks(wire::FRAME),
        "the newer view still gets its frame"
    );
    assert!(phone.refresh(2));
    assert_eq!(phone.bar(), 80.0);
    assert_eq!(phone.header(wire::WIDTH), 100);
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (1, 0));
}

#[test]
fn a_new_view_takes_over_from_one_that_never_stopped() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    phone.show(2, (200, 100));
    assert!(phone.refresh(2), "the new view gets a picture of its own");
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (1, 0));
}

#[test]
fn an_activity_that_finishes_closes_the_app_once_and_the_next_one_starts_it_anew() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    phone.count(5);
    phone.host.stopped(1);
    phone.host.destroyed(1, true);
    phone.host.destroyed(1, true);
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (1, 1));
    assert!(!phone.asks(wire::FINISH), "there is no activity to finish");

    phone.show(2, (200, 100));
    assert!(phone.refresh(2));
    assert_eq!(phone.bar(), 20.0);
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (2, 1));
}

#[test]
fn the_last_activity_that_finishes_ends_the_app_that_no_view_shows() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.host.stopped(1);
    phone.show(2, (200, 100));
    phone.host.destroyed(2, false);
    assert_eq!(phone.life.ended.get(), 0);
    phone.host.destroyed(1, true);
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (1, 1));
}

#[test]
fn an_older_view_that_shows_again_comes_with_a_new_number() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.host.stopped(1);
    phone.show(2, (100, 200));
    phone.refresh(2);
    phone.count(3);
    phone.host.stopped(2);
    phone.show(3, (200, 100));
    assert!(phone.refresh(3));
    assert_eq!(phone.bar(), 60.0);
    assert_eq!(phone.header(wire::WIDTH), 200);
    phone.host.destroyed(2, false);
    phone.count(4);
    assert!(phone.refresh(3));
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (1, 0));
}

#[test]
fn an_app_without_a_view_lives_on_and_sets_no_timer() {
    let hour = 3_600_000;
    let mut phone = Phone::new(Acts::After(Duration::from_millis(hour)));
    phone.show(1, (200, 100));
    phone.refresh(1);
    assert!((1..=hour as i32).contains(&phone.header(wire::WAIT)));
    phone.host.stopped(1);
    assert_eq!(phone.header(wire::WAIT), -1);
    phone.host.destroyed(1, false);
    assert_eq!(phone.header(wire::WAIT), -1);
    phone.show(2, (200, 100));
    phone.refresh(2);
    assert!((1..=hour as i32).contains(&phone.header(wire::WAIT)));
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (1, 0));
}

#[test]
fn a_timer_that_came_due_without_a_view_runs_at_the_return() {
    let wait = Duration::from_millis(5);
    let mut phone = Phone::new(Acts::After(wait));
    phone.show(1, (200, 100));
    phone.host.stopped(1);
    phone.host.destroyed(1, false);
    thread::sleep(wait);
    phone.show(2, (200, 100));
    assert!(phone.refresh(2));
    assert_eq!(phone.bar(), 40.0);
}

#[test]
fn a_time_that_passes_while_a_frame_is_asked_for_still_wakes_the_app() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    phone.host.until = Some(Instant::now());
    for (redraw, wait) in [(true, 100), (false, 0)] {
        phone.host.canvas.redraw.set(redraw);
        phone.host.answer();
        assert_eq!(phone.header(wire::WAIT), wait);
    }
}

#[test]
fn a_timer_is_due_when_the_wait_that_java_was_told_is_over() {
    let mut phone = Phone::new(Acts::After(Duration::from_millis(20)));
    phone.show(1, (200, 100));
    phone.refresh(1);
    let wait = phone.header(wire::WAIT);
    if wait >= 0 {
        assert!(wait <= 20 || phone.asks(wire::FRAME), "{wait} ms");
        thread::sleep(Duration::from_millis(wait as u64));
        phone.host.woke();
        assert!(phone.asks(wire::FRAME));
        phone.refresh(1);
    }
    assert_eq!(phone.header(wire::WAIT), -1);
    assert_eq!(phone.bar(), 40.0);
}

#[test]
fn a_wake_that_a_signal_interrupts_is_written_again() {
    struct Interrupted(Vec<io::ErrorKind>, Vec<u8>);
    impl Write for Interrupted {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            match self.0.pop() {
                Some(kind) => Err(kind.into()),
                None => self.1.write(bytes),
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut socket = Interrupted(vec![io::ErrorKind::Interrupted; 2], Vec::new());
    ring(&mut socket);
    assert_eq!(socket.1, [1]);
    let mut full = Interrupted(vec![io::ErrorKind::WouldBlock], Vec::new());
    ring(&mut full);
    assert_eq!(full.1, [], "it is readable already");
}

#[test]
fn another_thread_makes_the_descriptor_readable_until_the_app_was_called() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    let descriptor = phone.host.wakes(0).expect("a descriptor");
    let mut watched = UnixStream::from(descriptor);
    let sender = phone.life.sender.borrow().clone().expect("a sender");
    let sent = thread::spawn(move || (2..5).all(|count| sender.send(count).is_ok()));
    assert!(sent.join().expect("the thread sends"));
    assert_eq!(watched.read(&mut [0]).ok(), Some(1), "the thread sleeps on");

    phone.host.woke();
    assert!(phone.asks(wire::FRAME));
    assert!(phone.refresh(1));
    assert_eq!(phone.bar(), 80.0);
    let left = watched.read(&mut [0]);
    assert!(
        left.is_err(),
        "the descriptor would wake the thread forever"
    );
}

#[test]
fn a_value_of_another_thread_draws_one_frame_of_the_two_that_the_display_has_time_for() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (4000, 100));
    phone.refresh(1);
    let descriptor = phone.host.wakes(0).expect("a descriptor");
    let mut watched = UnixStream::from(descriptor);
    let sender = phone.life.sender.borrow().clone().expect("a sender");
    let (mut frames, mut pictures) = (0, 0);
    for refresh in 0..120 {
        if refresh % 2 == 0 {
            assert!(sender.send(2 + refresh).is_ok());
        }
        while watched.read(&mut [0; 8]).is_ok() {
            phone.host.woke();
        }
        if phone.asks(wire::FRAME) {
            frames += 1;
            pictures += u32::from(phone.refresh(1));
        }
    }
    assert_eq!((frames, pictures), (60, 60));
}

#[test]
fn a_signal_written_between_two_calls_makes_the_descriptor_readable() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 100));
    phone.refresh(1);
    let descriptor = phone.host.wakes(0).expect("a descriptor");
    let mut watched = UnixStream::from(descriptor);
    assert!(watched.read(&mut [0]).is_err(), "the app is idle");
    phone.count(3);
    phone.count(4);
    assert_eq!(
        watched.read(&mut [0; 8]).ok(),
        Some(1),
        "one call is enough"
    );
    phone.host.woke();
    assert!(phone.asks(wire::FRAME));
    assert!(phone.refresh(1));
    assert_eq!(phone.bar(), 80.0);
}

/// Starts an app that notes the insets and the back progress of each frame.
fn noting<T: PartialEq + 'static>(read: fn() -> T) -> (Host, Rc<RefCell<Vec<T>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let noted = Rc::clone(&seen);
    let main = move || {
        let noted = Rc::clone(&noted);
        let view = move || {
            panel()
                .width(move || {
                    noted.borrow_mut().push(read());
                    px(10.0)
                })
                .on_back(|| {})
        };
        run::run_with(WindowOptions::default(), view, |_| {}).expect("the options are sound");
    };
    (Host::new(main, log).expect("a pair of sockets"), seen)
}

const BARS: Edges<i32> = Edges {
    top: 60,
    right: 0,
    bottom: 40,
    left: 10,
};

#[test]
fn the_first_frame_knows_the_insets_in_logical_pixels() {
    let (mut host, seen) = noting(|| (window::safe_area(), window::keyboard_inset()));
    host.create(1, 0, 0, 2.0);
    host.insets(1, BARS, 30, false);
    host.started(1);
    seen.take();
    host.resized(1, 400, 800, 2.0);
    host.frame(1, 0);
    let bars = Edges {
        top: 30.0,
        right: 0.0,
        bottom: 20.0,
        left: 5.0,
    };
    assert_eq!(seen.take(), [], "the first layout knew them already");
    host.insets(1, BARS, 640, false);
    host.frame(1, 0);
    assert_eq!(seen.take(), [(bars, 300.0)], "above the bar at the bottom");
    host.resized(1, 400, 800, 4.0);
    host.frame(1, 0);
    let half = Edges {
        top: 15.0,
        right: 0.0,
        bottom: 10.0,
        left: 2.5,
    };
    assert_eq!(seen.take(), [(half, 150.0)], "at another density");
}

#[test]
fn a_keyboard_that_android_announces_waits_until_it_moves() {
    let (mut host, seen) = noting(window::keyboard_inset);
    host.create(1, 400, 800, 2.0);
    host.started(1);
    host.frame(1, 0);
    let mut place = |keyboard, ahead| {
        host.insets(1, BARS, keyboard, ahead);
        host.frame(1, 0);
    };
    place(0, false);
    place(640, true);
    for keyboard in [0, 140, 440, 640] {
        place(keyboard, false);
    }
    place(0, true);
    place(340, false);
    place(0, false);
    assert_eq!(seen.take(), [0.0, 50.0, 200.0, 300.0, 150.0, 0.0]);
}

/// An activity that follows the answers as `SmudgeActivity` does, on one level
/// of Android.
struct Follower {
    host: Host,
    level: u32,
    /// Whether a callback is registered, and how often that changed.
    registered: bool,
    changes: u32,
    /// How often Android's own way back ran.
    left: u32,
}

impl Follower {
    /// Follows the last answer, and the one to a refresh after it.
    fn follow(&mut self) {
        self.follow_answer();
        self.host.frame(1, 0);
        self.follow_answer();
    }

    fn follow_answer(&mut self) {
        let wanted = self.wanted();
        if self.level >= 33 && wanted != self.registered {
            self.registered = wanted;
            self.changes += 1;
        }
    }

    fn wanted(&self) -> bool {
        header(&self.host, wire::REQUESTS) & wire::BACK != 0
    }

    fn go_back(&mut self) {
        let taken = match self.level {
            33.. => self.registered,
            _ => self.wanted(),
        };
        if taken {
            self.host.back(1);
            assert!(
                !self.wanted(),
                "the answer says at once that nothing is left"
            );
            self.follow();
        } else {
            self.left += 1;
        }
    }
}

#[test]
fn the_back_action_is_the_systems_until_a_dialog_opens_and_after_it_closed() {
    for level in [29, 32, 33, 34, 36] {
        let open = RwSignal::new(false);
        let shown = open.clone();
        let main = move || {
            let open = shown.clone();
            let view = move || {
                panel().overlay_in(Layer::Dialog, open, Placement::Cover, || {
                    panel().opacity(|| {
                        let pulled = window::back_progress().map_or(0.0, |back| back.progress);
                        1.0 - pulled / 2.0
                    })
                })
            };
            run::run_with(WindowOptions::default(), view, |_| {}).expect("the options are sound");
        };
        let mut host = Host::new(main, log).expect("a pair of sockets");
        host.create(1, 400, 800, 2.0);
        host.started(1);
        let mut activity = Follower {
            host,
            level,
            registered: false,
            changes: 0,
            left: 0,
        };
        activity.follow();
        activity.go_back();
        assert_eq!((activity.left, activity.changes), (1, 0), "level {level}");

        open.set(true);
        activity.host.woke();
        activity.follow();
        if level >= 34 {
            activity.host.back_moves(1, 0.0, 0);
            activity.host.back_moves(1, 0.6, 0);
            activity.follow();
            activity.host.back_stops(1);
            activity.follow();
        }
        assert!(
            open.get(),
            "level {level}: a gesture let go of closes nothing"
        );
        assert_eq!(activity.changes, u32::from(level >= 33), "level {level}");
        activity.go_back();
        assert!(!open.get(), "level {level}");
        assert_eq!(activity.left, 1, "level {level}: the dialog took it");
        assert_eq!(
            activity.changes,
            2 * u32::from(level >= 33),
            "level {level}"
        );
        activity.go_back();
        assert_eq!(activity.left, 2, "level {level}");
    }
}

#[test]
fn a_back_gesture_ends_with_the_last_handler_and_reaches_no_other_view() {
    let page = RwSignal::new(true);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (shown, noted) = (page.clone(), Rc::clone(&seen));
    let main = move || {
        let (shown, noted) = (shown.clone(), Rc::clone(&noted));
        let view = move || {
            RenderEffect::new(move || {
                let pulled = window::back_progress();
                noted
                    .borrow_mut()
                    .push(pulled.map(|back| (back.progress, back.edge)));
            });
            panel().child(show(move || shown.get(), || panel().on_back(|| {})))
        };
        run::run_with(WindowOptions::default(), view, |_| {}).expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    host.create(1, 400, 800, 2.0);
    host.started(1);
    host.frame(1, 0);
    host.back_moves(2, 0.9, 1);
    host.back_moves(1, 0.5, 1);
    host.frame(1, 0);
    page.set(false);
    host.woke();
    host.frame(1, 0);
    host.back_moves(1, 0.7, 1);
    host.frame(1, 0);
    let moved = Some((0.5, Some(BackEdge::Right)));
    assert_eq!(seen.take(), [None, moved, None]);
}

#[test]
fn a_back_gesture_ends_with_the_surface_it_moved_over() {
    for recreated in [false, true] {
        let (mut host, seen) = noting(|| window::back_progress().map(|back| back.progress));
        host.create(1, 400, 800, 2.0);
        host.started(1);
        host.frame(1, 0);
        host.back_moves(1, 0.5, 0);
        host.frame(1, 0);
        host.stopped(1);
        let view = if recreated {
            host.create(2, 400, 800, 2.0);
            2
        } else {
            1
        };
        host.back_stops(1);
        host.started(view);
        host.frame(view, 0);
        assert_eq!(
            seen.take(),
            [None, Some(0.5), None],
            "recreated: {recreated}"
        );
    }
}

#[test]
fn a_view_without_a_surface_takes_no_back_action() {
    let open = RwSignal::new(true);
    let shown = open.clone();
    let main = move || {
        let open = shown.clone();
        let view = move || panel().overlay_in(Layer::Dialog, open, Placement::Cover, panel);
        run::run_with(WindowOptions::default(), view, |_| {}).expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    host.create(1, 400, 800, 2.0);
    host.started(1);
    host.frame(1, 0);
    host.stopped(1);
    host.back_moves(1, 0.5, 0);
    host.back(1);
    assert!(open.get(), "nobody sees what would close");
    host.started(1);
    host.back(1);
    assert!(!open.get());
}

#[test]
fn text_of_a_new_font_scale_is_drawn_like_text_of_that_size() {
    let show = |size: f32, scales: [f32; 2]| {
        let main = move || {
            let view = move || label("Hello").font_size(size);
            run::run(WindowOptions::default(), view).expect("the options are sound");
        };
        let mut host = Host::new(main, log).expect("a pair of sockets");
        host.create(1, 400, 200, 2.0);
        host.started(1);
        for scale in scales {
            host.font_scale(TextScale::SAMPLED.map(|size| scale * size));
            host.frame(1, 0);
        }
        picture(&host)
    };
    let (_, wanted, _) = show(32.0, [1.0, 1.0]);
    let (_, changed, _) = show(16.0, [1.0, 2.0]);
    let (_, small, _) = show(16.0, [1.0, 1.0]);
    let parts = |floats: &[f32]| {
        let (view, atlas) = floats.split_at(floats.len() / 2);
        let sides = |corners: &[f32; 8]| (corners[2] - corners[0], corners[5] - corners[1]);
        let sizes = |all: &[f32]| all.as_chunks::<8>().0.iter().map(sides).collect::<Vec<_>>();
        (view.to_vec(), sizes(view), sizes(atlas))
    };
    let (view, on_view, in_atlas) = parts(&changed);
    assert_eq!(on_view.len(), 5, "one part for each letter");
    assert_eq!(view, parts(&wanted).0);
    assert_eq!(
        on_view, in_atlas,
        "every letter has a glyph of its new size"
    );
    assert_ne!(view, parts(&small).0);
}

#[test]
fn the_font_scale_reaches_the_app_before_its_first_frame() {
    let (mut host, seen) = noting(|| text_scale().scaled(14.0, TextRole::Body));
    host.create(1, 400, 800, 2.0);
    host.font_scale(TextScale::SAMPLED.map(|size| 1.5 * size));
    host.started(1);
    host.frame(1, 0);
    assert_eq!(seen.borrow().last(), Some(&21.0));
}

#[test]
fn an_app_that_closes_itself_finishes_its_activity() {
    let mut phone = Phone::new(Acts::Closes(Duration::ZERO));
    phone.show(1, (200, 100));
    phone.host.woke();
    assert!(phone.asks(wire::FINISH));
    assert!(!phone.asks(wire::FRAME));
    assert_eq!(phone.life.ended.get(), 1);
    phone.host.stopped(1);
    phone.host.destroyed(1, true);
    assert!(!phone.asks(wire::FINISH));
    assert_eq!((phone.life.started.get(), phone.life.ended.get()), (1, 1));
}

#[test]
fn an_app_that_closes_when_its_view_goes_starts_anew_in_the_next_one() {
    let started = Rc::new(Cell::new(0));
    let counted = Rc::clone(&started);
    let main = move || {
        counted.set(counted.get() + 1);
        run::run_with(WindowOptions::default(), panel, |_| {
            RenderEffect::new(|| {
                if window::activity() == Activity::Stopped {
                    window::close();
                }
            });
        })
        .expect("the options are sound");
    };
    let mut host = Host::new(main, log).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.paused(1, true);
    host.create(2, 200, 100, 2.0);
    assert_eq!(header(&host, wire::REQUESTS) & wire::FINISH, 0);
    assert_eq!(started.get(), 2);
}

#[test]
fn a_main_without_an_app_says_so_and_finishes_the_activity() {
    let mut host = Host::new(|| {}, log).expect("a pair of sockets");
    host.create(1, 0, 0, 2.0);
    assert_eq!(LOG.take(), ["main returned without running an app"]);
    assert_eq!(header(&host, wire::REQUESTS), wire::FINISH);
}

/// The language, the direction, the formats, and whether the clock counts 24
/// hours.
type Spoken = (
    Option<String>,
    WritingDirection,
    Option<String>,
    Option<bool>,
);

/// A phone with an app that has texts in `languages` and notes what it reads.
fn speaking(languages: &'static [&'static str]) -> (Host, Rc<RefCell<Vec<Spoken>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let noted = Rc::clone(&seen);
    let main = move || {
        let noted = Rc::clone(&noted);
        let view = move || {
            RenderEffect::new(move || {
                let window::Locale {
                    formats, hours_24, ..
                } = window::locale();
                let shown = (window::language(), window::writing_direction());
                noted
                    .borrow_mut()
                    .push((shown.0, shown.1, formats, hours_24));
            });
            panel()
        };
        let options = WindowOptions::default().languages(languages.iter().copied());
        run::run(options, view).expect("the options are sound");
    };
    (Host::new(main, log).expect("a pair of sockets"), seen)
}

#[test]
fn an_app_follows_the_languages_of_the_person_from_its_start_on() {
    use WritingDirection::{LeftToRight, RightToLeft};

    let (mut host, seen) = speaking(&["en", "ar"]);
    let spoken = |language: &str, direction, formats: Option<&str>, hours_24| {
        let language = Some(String::from(language));
        (
            language,
            direction,
            formats.map(String::from),
            Some(hours_24),
        )
    };
    let mirrored = |host: &Host| header(host, wire::REQUESTS) & wire::MIRRORED != 0;
    host.locale("fr-FR,ar-EG,en-US", "fr-CA", true, None);
    host.create(1, 200, 100, 2.0);
    let arabic = spoken("ar", RightToLeft, Some("fr-CA"), true);
    assert_eq!(*seen.borrow(), [arabic], "the first build knows them");
    assert!(mirrored(&host));
    host.started(1);
    host.frame(1, 0);

    seen.borrow_mut().clear();
    host.locale("fr-FR,ar-EG,en-US", "fr-CA", true, None);
    assert!(seen.borrow().is_empty(), "nothing changed");
    host.locale("en-US-u-fw-mon", "en-US", false, None);
    assert_ne!(host.requests() & wire::FRAME, 0);
    host.frame(1, 1);
    let english = spoken("en", LeftToRight, Some("en-US"), false);
    assert_eq!(seen.take(), [english]);
    assert!(!mirrored(&host));

    host.locale("ar-EG", "ar-EG", false, None);
    host.stopped(1);
    host.destroyed(1, true);
    seen.borrow_mut().clear();
    host.create(2, 200, 100, 2.0);
    let last = |seen: &RefCell<Vec<Spoken>>| seen.borrow().last().cloned();
    let arabic = spoken("ar", RightToLeft, Some("ar-EG"), false);
    assert_eq!(last(&seen), Some(arabic));
    host.started(2);
    host.locale("", "", false, None);
    host.frame(2, 2);
    assert_eq!(last(&seen), Some(spoken("en", LeftToRight, None, false)));
}

#[test]
fn a_debug_build_says_when_the_package_lists_other_languages() {
    let cases: [(&[&str], Option<&str>, bool); 11] = [
        (&["en", "ar"], Some("ar,EN"), false),
        (&["en", "ar"], Some("en"), true),
        (&["en", "ar"], Some("en,ar,fr"), true),
        (&["en", "ar"], Some(""), true),
        (&["en", "ar"], None, false),
        (&["pt_BR", "iw"], Some("pt-BR,he"), false),
        (&["pt-BR", "he"], Some("pt-PT,he"), true),
        (&["en"], Some(""), false),
        (&["en"], Some("ar"), true),
        (&[], Some(""), false),
        (&[], Some("en,ar"), true),
    ];
    for (named, listed, differ) in cases {
        let (mut host, _) = speaking(named);
        LOG.take();
        host.locale("en-US", "en-US", true, listed.map(String::from));
        host.create(1, 200, 100, 2.0);
        host.locale("en-US", "en-US", true, listed.map(String::from));
        let log = LOG.take();
        assert_eq!(
            log.len(),
            usize::from(differ),
            "{named:?} {listed:?}: {log:?}"
        );
        assert!(log.iter().all(|line| line.contains(&named.join(", "))));
    }
}

#[test]
fn sizes_and_densities_that_make_no_sense_do_no_harm() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (-5, 100));
    assert!(!phone.asks(wire::FRAME));
    for density in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
        phone.host.resized(1, 0, 0, 2.0);
        phone.host.resized(1, 200, 100, density);
        assert!(phone.refresh(1));
        assert_eq!(phone.bar(), 10.0, "a density of {density} counts as one");
    }
}

#[test]
fn the_log_names_missing_drawing_once() {
    let mut host = Host::new(|| {}, log).expect("a pair of sockets");
    host.tell(0);
    assert!(LOG.take().is_empty());
    host.tell(3);
    host.tell(4);
    assert_eq!(LOG.take().len(), 1);
}

#[test]
fn a_pointer_fills_the_same_buffer_again() {
    let mut phone = Phone::new(Acts::Never);
    phone.show(1, (200, 200));
    let mut buffers = Vec::new();
    for action in [wire::DOWN, wire::MOVED, wire::MOVED, wire::UP] {
        let motion = Motion {
            action,
            which: 0,
            buttons: 0,
            who: &[0, 1],
            times: &[0],
            axes: &[20.0, 20.0, 1.0, 0.0, 0.0],
        };
        phone.host.motion(1, motion);
        let app = phone.host.app.as_mut().expect("the app has started");
        let spare = app.spare_inputs();
        buffers.push((spare.as_ptr(), spare.capacity()));
        assert!(spare.is_empty() && spare.capacity() > 0);
        app.event(ExternalEvent::Input(spare));
    }
    assert!(buffers.iter().all(|buffer| *buffer == buffers[0]));
}

#[test]
fn a_release_build_leaves_a_built_panic_message_out() {
    let built = String::from("no user called secret");
    for (message, all, shown) in [
        (&"the list is empty" as &(dyn Any + Send), false, true),
        (&built, true, true),
        (&built, false, false),
    ] {
        let line = describe_panic("src/lib.rs:7:3", message, all);
        assert!(line.contains("src/lib.rs:7:3"));
        assert_eq!(line.contains("empty") || line.contains("secret"), shown);
    }
}
