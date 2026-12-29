//! An app on a window that this crate provides through the public contract.
//! No window opens.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use consumer_platform_backend::{BAR, Loop};
use smudge_core::element::{Element, IntoElement, show};
use smudge_core::geometry::{Color, Corners, PixelRect, Rect, Size};
use smudge_core::input::InputEvent;
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Edges, px};
use smudge_core::text::{TextRole, TextScale, text_scale};
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_core::window::Activity::{Active, Paused, Stopped};
use smudge_core::window::{self, BackProgress, Capability, WindowAttributes};
use smudge_core::{channel as messages, timer};
use smudge_platform::backend::{ExternalEvent, Outcome, Setup};
use smudge_platform::{PlatformError, PresentStatsHandle, WindowOptions};

fn redraw() -> ExternalEvent {
    ExternalEvent::Redraw {
        refreshed: Instant::now(),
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
fn a_window_that_says_nothing_of_an_input_method_has_none() {
    let (hand, composes) = channel();
    let count = RwSignal::new(1);
    let _run = Loop::start(
        move || bar(&count),
        move |_| {
            let _ = hand.send(window::supports(Capability::InputMethod));
        },
    );
    assert_eq!(composes.recv(), Ok(false));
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
    run.send(redraw());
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
        run.driver.event(redraw());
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
    run.driver.event(redraw());
    assert!(run.screen.redraw.take(), "the write asked for a frame");
    run.driver.event(redraw());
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
    run.sleep();
    run.settle();
    assert!(sent.join().expect("the thread sends"));
    assert_eq!(count.get(), 2);

    run.open(100, 50, 1.0);
    run.shown();
    let sent = send(5);
    run.sleep();
    run.settle();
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
    run.sleep();
    run.settle();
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
    assert_eq!(size.get(), WindowOptions::default().window.size);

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
        run.send(redraw());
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
fn insets_and_the_text_scale_that_come_early_hold_for_the_first_frame() {
    let width = move || {
        let covered = window::safe_area().left + window::keyboard_inset();
        px(covered + text_scale().scaled(10.0, TextRole::Body))
    };
    let mut run = Loop::start(
        move || panel().child(panel().width(width).height(px(20.0)).background(BAR)),
        |_| {},
    );
    let insets = |left, keyboard| ExternalEvent::Insets {
        safe_area: Edges {
            left,
            ..Edges::all(0.0)
        },
        keyboard,
    };
    run.send(insets(7.0, 0.0));
    let scale = TextScale::sampled(TextScale::SAMPLED.map(|size| 2.0 * size));
    run.send(ExternalEvent::TextScale(scale));
    run.open(200, 100, 1.0);
    let bars: Vec<_> = run.shown().into_iter().map(|shown| shown.bars).collect();
    assert_eq!(bars, [[27.0]]);
    run.send(insets(7.0, 30.0));
    run.send(ExternalEvent::TextScale(TextScale::default()));
    let bars: Vec<_> = run.shown().into_iter().map(|shown| shown.bars).collect();
    assert_eq!(bars, [[57.0], [47.0]], "each change brings its frame");
}

#[test]
fn the_back_action_is_the_apps_while_it_has_a_handler() {
    let page = RwSignal::new(false);
    let shown = page.clone();
    let mut run = Loop::start(
        move || panel().child(show(move || shown.get(), || panel().on_back(window::close))),
        |_| {},
    );
    run.open(200, 100, 1.0);
    assert!(!run.driver.takes_back());
    page.set(true);
    run.settle();
    assert!(run.driver.takes_back());
    let progress = BackProgress::new(0.5, None);
    run.send(ExternalEvent::BackProgress(Some(progress)));
    run.send(ExternalEvent::BackProgress(None));
    assert!(run.driver.takes_back() && !run.driver.closing());
    run.driver.event(ExternalEvent::Back);
    assert!(run.driver.closing());
    assert!(!run.driver.takes_back(), "an app that closes takes nothing");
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
    let options = WindowAttributes::new()
        .size(Size::new(10.0, 10.0))
        .clear_color(Color::rgba(0, 0, 0, 100))
        .into();
    let refused = Setup::new(options, panel, |_| {});
    assert!(matches!(refused, Err(PlatformError::ClearColor)));
}

#[test]
fn a_pause_keeps_the_surface_and_each_change_of_the_activity_arrives_once() {
    let count = RwSignal::new(1);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (drawn, log) = (count.clone(), Rc::clone(&heard));
    let mut run = Loop::start(
        move || {
            RenderEffect::new(move || log.borrow_mut().push(window::activity()));
            bar(&drawn)
        },
        |_| {},
    );
    run.open(100, 50, 1.0);
    assert_eq!(heard.take(), [Active]);
    run.shown();

    run.driver.event(ExternalEvent::Paused(true));
    assert_eq!(heard.take(), [Paused], "before any frame");
    assert_eq!(run.screen.presenters.get(), 1);
    count.set(2);
    run.settle();
    assert_eq!(run.shown()[0].bars, [20.0], "a paused app draws a change");
    run.send(ExternalEvent::Paused(false));
    assert_eq!(heard.take(), [Active]);
    assert_eq!(run.shown(), [], "the surface kept its picture");

    run.driver.event(ExternalEvent::Paused(true));
    run.driver.event(ExternalEvent::SurfaceLost);
    assert_eq!(heard.take(), [Paused, Stopped], "without a turn");
    run.lose();
    run.open(100, 50, 1.0);
    run.send(ExternalEvent::Paused(false));
    assert_eq!(heard.take(), [Paused, Active]);
}

/// An app whose tick makes its bar ten pixels wider in each frame.
fn ticks() -> Loop {
    let count = RwSignal::new(1);
    let ticking = count.clone();
    Loop::start(
        move || bar(&count),
        move |app| app.set_tick(move |_| ticking.update(|count| *count += 1)),
    )
}

/// An app whose bar animates and is as wide as the milliseconds it moved for.
fn moves() -> Loop {
    struct Moving;
    impl Widget for Moving {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            let width = (cx.now * 1000.0) as f32 + 1.0;
            out.push(PaintOp::FillRect {
                rect: Rect::new(0.0, 0.0, width, 20.0),
                radius: Corners::ZERO,
                brush: BAR.into(),
            });
        }

        fn animating(&self, _: &PaintCx<'_>) -> bool {
            true
        }
    }
    Loop::start(
        || Element::new(Moving).width(px(100.0)).height(px(20.0)),
        |_| {},
    )
}

#[test]
fn what_moves_on_its_own_asks_for_nothing_while_the_app_is_paused() {
    for start in [ticks, moves] {
        let mut run = start();
        run.screen.open.set(true);
        run.driver.event(ExternalEvent::SurfaceCreated {
            size: (100, 50),
            scale: 1.0,
        });
        let start = Instant::now();
        let at = |frame| start + Duration::from_millis(16) * frame;
        for frame in 0..3 {
            assert!(run.refresh(at(frame)).0);
        }
        let before = run.shown().pop().expect("it moves").bars[0];

        run.driver.event(ExternalEvent::Paused(true));
        run.refresh(at(3));
        let (wanted, until) = run.refresh(at(4));
        assert_eq!((wanted, until), (false, None));
        run.driver.event(ExternalEvent::SurfaceLost);
        run.driver.event(ExternalEvent::SurfaceCreated {
            size: (100, 50),
            scale: 1.0,
        });
        run.refresh(Instant::now());
        run.shown();
        thread::sleep(Duration::from_millis(500));
        run.driver.event(ExternalEvent::Paused(false));
        assert!(run.refresh(Instant::now()).0, "the return asks for a frame");
        let after = run.shown().pop().expect("it moves on").bars[0];
        assert!(
            (0.0..=30.0).contains(&(after - before)),
            "from {before} to {after}"
        );
        assert!(run.refresh(Instant::now()).0);
    }
}

#[test]
fn values_faster_than_the_display_cost_one_frame_for_each_refresh() {
    for rate in [60, 120] {
        let count = RwSignal::new(0);
        let received = Rc::new(RefCell::new(Vec::new()));
        let (hand, senders) = channel();
        let (written, log) = (count.clone(), Rc::clone(&received));
        let mut run = Loop::start(
            move || bar(&count),
            move |_| {
                let shown = messages::channel(move |value| {
                    log.borrow_mut().push(value);
                    written.set(value);
                });
                let _ = hand.send((shown, messages::channel(|_: u32| {})));
            },
        );
        let (sender, unseen) = senders.recv().expect("the app was set up");
        run.open(200_000, 50, 1.0);
        let (begin, begun) = channel::<u32>();
        let (end, ended) = channel();
        let worker = thread::spawn(move || {
            let mut next = 1;
            for last in begun {
                (next..=last).for_each(|value| sender.send(value).expect("the app runs"));
                next = last + 1;
                end.send(()).expect("the test runs");
            }
        });
        run.shown();
        let start = Instant::now();
        for refresh in 1..=10 * rate {
            let last = 1000 * refresh / rate;
            begin.send(last).expect("the thread runs");
            ended.recv().expect("the thread runs");
            let woken = Instant::now();
            let until = run.sleep().expect("the frame may never come");
            assert!(until >= woken + Duration::from_millis(100));
            assert_eq!(run.wakes(), 0, "one wake is enough for {last}");
            let (wanted, until) = run.refresh(start + Duration::from_secs(1) * refresh / rate);
            assert_eq!((wanted, until), (true, None));
            let shown = run.shown();
            assert_eq!(shown.len(), 1);
            assert_eq!(shown[0].bars, [10.0 * last as f32]);
            assert!(!run.refresh(Instant::now()).0, "nothing new came");
        }
        drop(begin);
        worker.join().expect("every value was sent");
        assert!(received.take().into_iter().eq(1..=10_000));

        (0..1000).for_each(|value| unseen.send(value).expect("the app runs"));
        run.sleep();
        run.settle();
        assert_eq!(run.shown(), [], "nothing changed on the screen");
    }
}

#[test]
fn a_stopped_app_hears_a_message_and_closes_without_a_deadline_or_a_frame() {
    let state = RwSignal::new(0);
    let (hand, sender) = channel();
    let (written, read) = (state.clone(), state);
    let mut run = Loop::start(
        move || {
            timer::every(Duration::from_millis(1), || {}).detach();
            RenderEffect::new(move || {
                if read.get() == 7 && window::activity() == Stopped {
                    window::close();
                }
            });
            panel()
        },
        move |app| {
            app.set_tick(|_| {});
            let _ = hand.send(messages::channel(move |value| written.set(value)));
        },
    );
    let sender = sender.recv().expect("the app was set up");
    run.screen.open.set(true);
    run.driver.event(ExternalEvent::SurfaceCreated {
        size: (100, 50),
        scale: 1.0,
    });
    run.refresh(Instant::now());
    run.lose();
    run.screen.offered.take();
    assert_eq!(run.driver.turn(), None, "no deadline wakes the process");
    let task = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        sender.send(7).is_ok()
    });
    assert_eq!(run.sleep(), None);
    assert!(task.join().expect("the task ends"));
    assert!(run.driver.closing(), "the effect closed the app");
    assert_eq!(run.screen.offered.take(), [[]; 0]);
}
