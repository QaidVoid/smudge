//! A widget that animates asks for frames only while what it paints shows,
//! and asks again once a scroll brings it back into view.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::{Overflow, px};
use smudge_core::timer::{self, VirtualClock};
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_core::window::{Activity, WindowAttributes};
use smudge_test::Harness;

/// One frame of a 60-hertz display.
const TICK: Duration = Duration::from_millis(16);

/// A box that fills itself and animates for ever, counting its paints.
struct Beacon {
    paints: Rc<Cell<u32>>,
}

impl Widget for Beacon {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.paints.set(self.paints.get() + 1);
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: Color::rgb(200, 30, 30).into(),
        });
    }

    fn animating(&self, _cx: &PaintCx<'_>) -> bool {
        true
    }
}

#[test]
fn an_animating_widget_scrolled_out_of_view_stops_and_resumes_in_view() {
    let paints = Rc::new(Cell::new(0u32));
    let offset = RwSignal::new(0.0_f32);
    let (counted, scrolled) = (Rc::clone(&paints), offset.clone());
    let mut harness = Harness::new(60.0, 40.0, 1.0, move || {
        let scrolled = scrolled.clone();
        panel()
            .width(px(60.0))
            .height(px(40.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || Point {
                x: 0.0,
                y: scrolled.get(),
            })
            .child(
                Element::new(Beacon {
                    paints: Rc::clone(&counted),
                })
                .width(px(50.0))
                .height(px(20.0))
                .shrink(0.0),
            )
            .child(panel().height(px(200.0)).shrink(0.0))
    });
    harness.frame();
    harness.advance(TICK);
    assert!(harness.app().is_animating(), "in view it animates");

    offset.set(100.0);
    harness.advance(TICK);
    harness.advance(TICK);
    assert!(
        !harness.app().is_animating(),
        "out of view it asks for no frames"
    );
    let before = paints.get();
    harness.advance(TICK);
    assert_eq!(paints.get(), before, "and paints no more");

    offset.set(0.0);
    harness.advance(TICK);
    assert!(paints.get() > before, "back in view it paints");
    assert!(harness.app().is_animating(), "and animates again");
    harness.assert_matches_full_repaint();
}

/// A box that animates for ever and notes the milliseconds it is painted at.
struct Stopwatch(Rc<RefCell<Vec<f64>>>);

impl Widget for Stopwatch {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.0.borrow_mut().push((cx.now * 1000.0).round());
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: Color::rgb(200, 30, 30).into(),
        });
    }

    fn animating(&self, _cx: &PaintCx<'_>) -> bool {
        true
    }
}

#[test]
fn motion_follows_the_time_of_the_frame_and_stands_still_while_the_app_is_not_active() {
    let painted = Rc::new(RefCell::new(Vec::new()));
    let (noted, start) = (Rc::clone(&painted), Instant::now());
    let clock = VirtualClock::new(start);
    let mut app = App::with_clock(
        AppConfig {
            viewport: Size {
                width: 60.0,
                height: 40.0,
            },
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        clock.clone().into(),
        move || {
            Element::new(Stopwatch(noted))
                .width(px(50.0))
                .height(px(20.0))
        },
    );
    let ticks = Rc::new(RefCell::new(Vec::new()));
    let ticked = Rc::clone(&ticks);
    app.set_tick(move |now| ticked.borrow_mut().push((now - start).as_millis()));
    let at = |milliseconds| start + Duration::from_millis(milliseconds);

    clock.advance(Duration::from_millis(21));
    app.frame_at(at(16));
    clock.advance(Duration::from_millis(12));
    app.frame_at(at(32));
    app.frame_at(at(30));
    assert_eq!(painted.take(), [16.0, 32.0, 32.0], "time never goes back");

    clock.advance(Duration::from_millis(7));
    app.set_activity(Activity::Paused);
    clock.advance(Duration::from_millis(500));
    app.frame();
    app.set_activity(Activity::Stopped);
    clock.advance(Duration::from_millis(460));
    app.set_activity(Activity::Active);
    app.frame_at(at(990));
    clock.advance(Duration::from_millis(20));
    app.frame_at(at(1016));
    assert_eq!(painted.take(), [40.0, 40.0, 56.0]);
    assert_eq!(ticks.take(), [16, 32, 33, 1000, 1016]);
}

#[test]
fn every_surface_moves_by_its_own_frames_and_stands_still_with_the_app() {
    let start = Instant::now();
    let clock = VirtualClock::new(start);
    let at = |milliseconds| start + Duration::from_millis(milliseconds);
    let [first, second, late] = [(); 3].map(|()| Rc::new(RefCell::new(Vec::new())));
    let show = |painted: &Rc<RefCell<Vec<f64>>>| {
        let painted = Rc::clone(painted);
        move || {
            Element::new(Stopwatch(painted))
                .width(px(50.0))
                .height(px(20.0))
        }
    };
    let mut app = App::with_clock(small(), clock.clone().into(), show(&first));
    let attributes = || WindowAttributes::new().size(Size::new(60.0, 40.0));
    let other = app.open_surface(attributes(), show(&second)).id();
    clock.advance(Duration::from_millis(40));
    app.frame_at(at(32));
    let draw = |app: &mut App, surface, time| {
        let mut surface = app.surface_mut(surface).expect("it is open");
        surface.frame_at(at(time));
    };
    draw(&mut app, other, 24);
    draw(&mut app, other, 40);
    app.frame_at(at(40));
    assert_eq!(first.take(), [32.0, 40.0]);
    assert_eq!(second.take(), [24.0, 40.0], "the other's frame came later");

    app.set_activity(Activity::Paused);
    let opened = app.open_surface(attributes(), show(&late)).id();
    clock.advance(Duration::from_millis(500));
    draw(&mut app, opened, 540);
    app.surface_mut(other)
        .expect("it is open")
        .set_activity(Activity::Active);
    clock.advance(Duration::from_millis(16));
    app.frame_at(at(556));
    draw(&mut app, other, 548);
    draw(&mut app, opened, 556);
    assert_eq!(first.take(), [56.0]);
    assert_eq!(second.take(), [48.0]);
    assert_eq!(
        late.take(),
        [40.0, 56.0],
        "it opened while time stood still"
    );
}

fn small() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 60.0,
            height: 40.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

#[test]
fn an_app_that_is_not_active_draws_a_change_without_its_tick() {
    let width = RwSignal::new(10.0);
    let shown = width.clone();
    let mut app = App::new(small(), move || {
        panel().child(
            panel()
                .width(move || px(shown.get()))
                .height(px(20.0))
                .background(Color::rgb(200, 30, 30)),
        )
    });
    let ticks = Rc::new(Cell::new(0));
    let ticked = Rc::clone(&ticks);
    app.set_tick(move |_| ticked.set(ticked.get() + 1));
    app.frame();
    app.set_activity(Activity::Paused);
    app.frame();
    width.set(20.0);
    assert!(!app.frame().damage.is_empty(), "the change is drawn");
    assert_eq!(ticks.get(), 1);
    app.set_activity(Activity::Active);
    app.frame();
    assert_eq!(ticks.get(), 2);
}

#[test]
fn a_tick_never_gets_a_time_before_what_the_app_handled_already() {
    let start = Instant::now();
    let clock = VirtualClock::new(start);
    let at = |milliseconds| start + Duration::from_millis(milliseconds);
    let mut app = App::with_clock(small(), clock.clone().into(), || {
        timer::after(Duration::from_millis(110), || {});
        panel().width(px(50.0)).height(px(20.0))
    });
    let ticks = Rc::new(RefCell::new(Vec::new()));
    let ticked = Rc::clone(&ticks);
    app.set_tick(move |now| ticked.borrow_mut().push((now - start).as_millis()));
    clock.advance(Duration::from_millis(90));
    app.frame_at(at(90));

    clock.advance(Duration::from_millis(15));
    app.handle_event(InputEvent::PointerMoved {
        position: Point { x: 5.0, y: 5.0 },
        pointer: Pointer::MOUSE,
    });
    clock.advance(Duration::from_millis(2));
    app.frame_at(at(100));
    app.frame_at(at(108));
    assert_eq!(ticks.take(), [90, 105, 108], "after an input");

    clock.advance(Duration::from_millis(8));
    app.frame_at(at(112));
    assert_eq!(ticks.take(), [115], "after a timer that was due");
}

#[test]
fn a_frame_without_a_time_of_its_own_starts_after_what_was_due() {
    let start = Instant::now();
    let clock = VirtualClock::new(start);
    let slow = clock.clone();
    let mut app = App::with_clock(small(), clock.clone().into(), move || {
        let slow = slow.clone();
        timer::after(Duration::from_millis(10), move || {
            slow.advance(Duration::from_millis(5));
        });
        panel().width(px(50.0)).height(px(20.0))
    });
    let ticks = Rc::new(RefCell::new(Vec::new()));
    let ticked = Rc::clone(&ticks);
    app.set_tick(move |now| ticked.borrow_mut().push((now - start).as_millis()));
    clock.advance(Duration::from_millis(10));
    app.frame();
    assert_eq!(ticks.take(), [15]);
}

#[test]
fn a_tick_never_gets_a_time_before_what_an_effect_saw_in_the_frame_before() {
    let start = Instant::now();
    let clock = VirtualClock::new(start);
    let since = move |now: Instant| (now - start).as_millis();
    let times = Rc::new(RefCell::new(Vec::new()));
    let count = RwSignal::new(0);
    let (seen, counted) = (Rc::clone(&times), count.clone());
    let mut app = App::with_clock(small(), clock.clone().into(), move || {
        panel().width(move || {
            counted.get();
            seen.borrow_mut().push(("effect", since(timer::now())));
            px(50.0)
        })
    });
    let ticked = Rc::clone(&times);
    app.set_tick(move |now| ticked.borrow_mut().push(("tick", since(now))));
    app.frame();
    times.take();
    count.set(1);
    clock.advance(Duration::from_millis(41));
    app.frame_at(start + Duration::from_millis(28));
    app.frame_at(start + Duration::from_millis(36));
    assert_eq!(times.take(), [("tick", 28), ("effect", 41), ("tick", 41)]);
}

/// Flings a list, draws the frames that `shown` names, and returns where the
/// list stands after each. Each one names its time, when it is drawn and
/// whether the app was inactive before it.
fn flung(shown: &[(u64, u64, bool)]) -> Vec<f32> {
    let start = Instant::now();
    let clock = VirtualClock::new(start);
    let offset = RwSignal::new(0.0_f32);
    let mut app = App::with_clock(small(), clock.clone().into(), || {
        let (room, write, scrolled) = (offset.clone(), offset.clone(), offset.clone());
        panel()
            .on_pan(
                move || Rect::new(0.0, -room.get(), 0.0, 10000.0 - room.get()),
                move |step| write.update(|offset| *offset += step.y),
            )
            .scroll_offset(move || Point {
                x: 0.0,
                y: scrolled.get(),
            })
            .child(panel().width(px(60.0)).height(px(10000.0)))
    });
    app.frame();
    let at = |y| Point { x: 30.0, y };
    let (button, pointer) = (PointerButton::Primary, Pointer::touch(PointerId(1)));
    app.handle_event(InputEvent::PointerDown {
        position: at(38.0),
        button,
        pointer,
    });
    for step in 1..=4 {
        clock.advance(Duration::from_millis(8));
        app.handle_event(InputEvent::PointerMoved {
            position: at(38.0 - 9.0 * step as f32),
            pointer,
        });
        app.frame();
    }
    app.handle_event(InputEvent::PointerUp {
        position: at(2.0),
        button,
        pointer,
    });
    let lifted = clock.now();
    shown
        .iter()
        .map(|&(time, drawn, paused)| {
            let drawn = lifted + Duration::from_millis(drawn);
            if paused {
                app.set_activity(Activity::Paused);
                clock.advance(drawn - clock.now());
                app.set_activity(Activity::Active);
            } else {
                clock.advance(drawn - clock.now());
            }
            app.handle_event(InputEvent::PointerMoved {
                position: at(2.0),
                pointer: Pointer::MOUSE,
            });
            app.frame_at(lifted + Duration::from_millis(time));
            offset.get()
        })
        .collect()
}

#[test]
fn a_fling_follows_the_time_of_the_frame_and_stands_still_while_the_app_is_not_active() {
    let even = flung(&[(16, 16, false), (32, 32, false), (48, 48, false)]);
    assert!(even[0] < even[1] && even[1] < even[2], "{even:?}");
    assert_eq!(
        flung(&[(16, 21, false), (32, 33, false), (48, 59, false)]),
        even,
        "a frame drawn late shows its own time"
    );
    assert_eq!(
        flung(&[(16, 16, false), (532, 516, true), (548, 548, false)]),
        even,
        "a pause of 500 ms leaves the rest of the way as it was"
    );
}
