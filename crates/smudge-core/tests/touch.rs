//! Behavior of fingers and pens: what presses, what scrolls, what a cancel
//! ends and which node hears a gesture.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::app::App;
use smudge_core::element::{Element, IntoElement, Layer, Placement, TOOLTIP_DELAY, for_each, show};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{
    Drag, GestureEvent, GesturePhase, Handled, InputEvent, Key, Pointer, PointerButton, PointerId,
    PointerKind,
};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, Overflow, px};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::window::{self, Haptic, WindowAttributes};
use smudge_test::Harness;

type Log = Rc<RefCell<Vec<String>>>;

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn finger(id: u64) -> Pointer {
    Pointer::touch(PointerId(id))
}

fn down(harness: &mut Harness, pointer: Pointer, position: Point) {
    harness.event(InputEvent::PointerDown {
        position,
        button: PointerButton::Primary,
        pointer,
    });
}

fn moved(harness: &mut Harness, pointer: Pointer, position: Point) {
    harness.event(InputEvent::PointerMoved { position, pointer });
}

fn up(harness: &mut Harness, pointer: Pointer, position: Point) {
    harness.event(InputEvent::PointerUp {
        position,
        button: PointerButton::Primary,
        pointer,
    });
}

fn cancel(harness: &mut Harness, pointer: Pointer) {
    harness.event(InputEvent::PointerCancelled { pointer });
}

fn say(log: &Log, line: impl Into<String>) {
    log.borrow_mut().push(line.into());
}

fn lines(log: &Log) -> Vec<String> {
    std::mem::take(&mut log.borrow_mut())
}

/// A box that writes everything the press under it does into `log`.
fn target(log: &Log) -> Element<Panel> {
    let (press, pressed, released, cancelled, hover) = (
        Rc::clone(log),
        Rc::clone(log),
        Rc::clone(log),
        Rc::clone(log),
        Rc::clone(log),
    );
    panel()
        .width(px(100.0))
        .height(px(100.0))
        .on_press(move || say(&press, "press"))
        .on_pointer_down(move |_| say(&pressed, "down"))
        .on_pointer_up(move |_| say(&released, "up"))
        .on_pointer_cancel(move || say(&cancelled, "cancel"))
        .on_hover(move |inside| say(&hover, format!("hover {inside}")))
}

fn harness(child: impl IntoElement) -> Harness {
    let mut harness = Harness::new(300.0, 300.0, 1.0, || panel().child(child));
    harness.frame();
    harness
}

/// A box that a finger scrolls up and down between 0 and 1000, around
/// `child`.
fn scroller(offset: &RwSignal<f32>, child: impl IntoElement) -> Element<Panel> {
    let (read, write) = (offset.clone(), offset.clone());
    panel()
        .width(px(200.0))
        .height(px(200.0))
        .on_pan(
            move || Rect::new(0.0, -read.get(), 0.0, 1000.0 - read.get()),
            move |step| write.update(|offset| *offset = (*offset + step.y).clamp(0.0, 1000.0)),
        )
        .child(child)
}

#[test]
fn a_tap_presses_without_hover_and_leaves_none_behind() {
    let log = Log::default();
    let mut harness = harness(target(&log));
    harness.move_to(at(20.0, 20.0));
    assert_eq!(lines(&log), ["hover true"]);

    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.frame();
    up(&mut harness, finger(1), at(50.0, 50.0));
    harness.settle();
    assert_eq!(lines(&log), ["hover false", "down", "press", "up"]);

    harness.move_to(at(30.0, 30.0));
    assert_eq!(lines(&log), ["hover true"], "the mouse hovers again");
}

#[test]
fn a_cancelled_finger_presses_nothing_and_its_id_starts_fresh() {
    let log = Log::default();
    let mut harness = harness(target(&log));
    down(&mut harness, finger(1), at(50.0, 50.0));
    cancel(&mut harness, finger(1));
    assert_eq!(lines(&log), ["down", "cancel"]);

    up(&mut harness, finger(1), at(50.0, 50.0));
    moved(&mut harness, finger(1), at(60.0, 50.0));
    assert!(lines(&log).is_empty(), "the finger is gone");

    down(&mut harness, finger(1), at(50.0, 50.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["down", "press", "up"]);
}

#[test]
fn a_finger_whose_end_was_lost_starts_fresh_when_its_id_returns() {
    let log = Log::default();
    let mut harness = harness(target(&log));
    down(&mut harness, finger(1), at(50.0, 50.0));
    down(&mut harness, finger(1), at(50.0, 50.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["down", "cancel", "down", "press", "up"]);
}

#[test]
fn a_cancelled_button_hold_ends_without_a_release() {
    let log = Log::default();
    let (taken, released, cancelled) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
    let mut harness = harness(
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_button_down(move |event| {
                say(&taken, format!("{:?}", event.pointer.kind));
                Handled::Yes
            })
            .on_button_up(move |_| say(&released, "up"))
            .on_pointer_cancel(move || say(&cancelled, "cancel")),
    );
    down(&mut harness, finger(1), at(50.0, 50.0));
    cancel(&mut harness, finger(1));
    assert_eq!(lines(&log), ["Touch", "cancel"]);
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert!(lines(&log).is_empty());
}

#[test]
fn a_waiting_press_runs_when_the_finger_is_lifted() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, target(&log)));
    down(&mut harness, finger(1), at(50.0, 50.0));
    moved(&mut harness, finger(1), at(53.0, 55.0));
    assert!(lines(&log).is_empty(), "the finger may still scroll");
    up(&mut harness, finger(1), at(53.0, 55.0));
    assert_eq!(lines(&log), ["down", "press", "up"]);
    assert_eq!(offset.get(), 0.0);
}

/// The finger rolls over the edge of what it presses, by less than it takes to scroll.
#[test]
fn a_tap_that_trembles_over_an_edge_presses_what_it_came_down_on() {
    for scrolls in [true, false] {
        let log = Log::default();
        let offset = RwSignal::new(0.0);
        let rows = panel().column().child(target(&log)).child(target(&log));
        let mut harness = if scrolls {
            harness(scroller(&offset, rows))
        } else {
            harness(rows)
        };
        down(&mut harness, finger(1), at(50.0, 97.0));
        moved(&mut harness, finger(1), at(50.0, 102.0));
        up(&mut harness, finger(1), at(50.0, 102.0));
        assert_eq!(lines(&log), ["down", "press", "up"], "scrolls: {scrolls}");
        assert_eq!(offset.get(), 0.0);
    }
}

#[test]
fn a_pan_takes_the_press_and_starts_at_the_slop() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, target(&log)));
    down(&mut harness, finger(1), at(50.0, 90.0));
    moved(&mut harness, finger(1), at(50.0, 70.0));
    assert_eq!(offset.get(), 12.0, "the first eight pixels move nothing");
    moved(&mut harness, finger(1), at(50.0, 75.0));
    assert_eq!(offset.get(), 7.0);
    cancel(&mut harness, finger(1));
    assert!(lines(&log).is_empty());
    assert_eq!(offset.get(), 7.0);
    assert!(!harness.app().is_animating(), "a cancel leaves no fling");
}

#[test]
fn a_waiting_press_shows_after_a_moment_and_a_pan_takes_the_look_away() {
    let offset = RwSignal::new(0.0);
    let plain = smudge_core::geometry::Color::rgb(10, 20, 30);
    let lit = smudge_core::geometry::Color::rgb(200, 100, 50);
    let mut harness = harness(scroller(
        &offset,
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .background(plain)
            .pressed(move |style| style.background(lit)),
    ));
    let shown = |harness: &mut Harness| harness.pixel(50, 50).map(|[red, ..]| red);
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.settle();
    assert_eq!(shown(&mut harness), Some(10));
    harness.advance(Duration::from_millis(100));
    assert_eq!(shown(&mut harness), Some(200));
    moved(&mut harness, finger(1), at(50.0, 30.0));
    harness.settle();
    assert_eq!(shown(&mut harness), Some(10));
    cancel(&mut harness, finger(1));

    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(100));
    moved(&mut harness, finger(1), at(70.0, 50.0));
    harness.settle();
    assert_eq!(
        shown(&mut harness),
        Some(10),
        "a tap that strayed shows not"
    );
    cancel(&mut harness, finger(1));

    down(&mut harness, finger(1), at(50.0, 50.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    harness.settle();
    assert_eq!(shown(&mut harness), Some(200), "a short tap shows too");
    assert!(harness.app().next_deadline().is_some());
    harness.advance(Duration::from_millis(64));
    assert_eq!(shown(&mut harness), Some(10));
    assert!(harness.app().next_deadline().is_none());
}

#[test]
fn the_deepest_node_that_can_move_that_way_takes_the_pan() {
    let (outer, inner) = (RwSignal::new(500.0), RwSignal::new(0.0));
    let mut harness = harness(scroller(
        &outer,
        scroller(&inner, panel().height(px(200.0))),
    ));
    down(&mut harness, finger(1), at(50.0, 100.0));
    moved(&mut harness, finger(1), at(50.0, 118.0));
    assert_eq!((outer.get(), inner.get()), (490.0, 0.0));
    cancel(&mut harness, finger(1));

    down(&mut harness, finger(1), at(50.0, 100.0));
    moved(&mut harness, finger(1), at(50.0, 82.0));
    assert_eq!((outer.get(), inner.get()), (490.0, 10.0));
}

#[test]
fn a_list_at_its_end_still_takes_the_drag_from_the_press() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, target(&log)));
    down(&mut harness, finger(1), at(50.0, 50.0));
    moved(&mut harness, finger(1), at(50.0, 70.0));
    moved(&mut harness, finger(1), at(50.0, 60.0));
    assert_eq!(offset.get(), 10.0, "turning back scrolls at once");
    cancel(&mut harness, finger(1));
    assert!(lines(&log).is_empty());
}

#[test]
fn a_drift_across_the_scroll_axis_neither_presses_nor_stops_a_later_pan() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, target(&log)));
    down(&mut harness, finger(1), at(50.0, 90.0));
    moved(&mut harness, finger(1), at(62.0, 88.0));
    assert!(lines(&log).is_empty());
    moved(&mut harness, finger(1), at(62.0, 72.0));
    assert_eq!(offset.get(), 10.0);
    cancel(&mut harness, finger(1));
}

#[test]
fn a_node_that_drags_takes_the_axis_that_does_not_scroll() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let drags = Rc::clone(&log);
    let mut harness = harness(scroller(
        &offset,
        target(&log).on_drag(move |step| {
            say(&drags, format!("{step:?}"));
            Handled::Yes
        }),
    ));
    down(&mut harness, finger(1), at(50.0, 50.0));
    moved(&mut harness, finger(1), at(62.0, 50.0));
    moved(&mut harness, finger(1), at(62.0, 90.0));
    assert_eq!(
        lines(&log),
        [
            "down",
            "Moved(Point { x: 62.0, y: 50.0 })",
            "Moved(Point { x: 62.0, y: 90.0 })"
        ]
    );
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn a_second_finger_takes_the_pan_over_without_a_jump() {
    let offset = RwSignal::new(100.0);
    let mut harness = harness(scroller(&offset, panel()));
    down(&mut harness, finger(1), at(50.0, 100.0));
    moved(&mut harness, finger(1), at(50.0, 82.0));
    assert_eq!(offset.get(), 110.0);
    down(&mut harness, finger(2), at(150.0, 30.0));
    assert_eq!(offset.get(), 110.0);
    moved(&mut harness, finger(1), at(50.0, 60.0));
    assert_eq!(offset.get(), 110.0, "the first finger rests");
    moved(&mut harness, finger(2), at(150.0, 25.0));
    assert_eq!(offset.get(), 115.0);
    up(&mut harness, finger(2), at(150.0, 25.0));
    assert_eq!(offset.get(), 115.0);
    assert!(
        !harness.app().is_animating(),
        "a finger still holds the content"
    );
    moved(&mut harness, finger(1), at(50.0, 57.0));
    assert_eq!(offset.get(), 118.0);
}

#[test]
fn a_handed_over_finger_scrolls_from_where_it_went_down() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, target(&log)));
    let began = harness.app().now();
    let sample = |step: u64| finger(7).with_time(began + Duration::from_millis(step * 10));
    harness.event(InputEvent::PointerHandedOver {
        position: at(50.0, 90.0),
        pointer: sample(0),
    });
    assert_eq!(offset.get(), 0.0);
    for step in 1..=3 {
        moved(
            &mut harness,
            sample(step),
            at(50.0, 90.0 - 10.0 * step as f32),
        );
    }
    assert_eq!(offset.get(), 22.0);
    up(&mut harness, sample(3), at(50.0, 60.0));
    assert!(lines(&log).is_empty(), "it presses nothing");
    let start = offset.get();
    harness.advance(Duration::from_millis(40));
    let speed = (offset.get() - start) / 0.04;
    assert!(
        (900.0..1000.0).contains(&speed),
        "it leaves at a thousand pixels per second, was {speed}"
    );
}

#[test]
fn a_handed_over_finger_that_stays_put_presses_nothing() {
    let log = Log::default();
    let mut harness = harness(target(&log));
    harness.event(InputEvent::PointerHandedOver {
        position: at(50.0, 50.0),
        pointer: finger(7),
    });
    harness.advance(Duration::from_secs(1));
    up(&mut harness, finger(7), at(50.0, 50.0));
    assert!(lines(&log).is_empty());
}

#[test]
fn a_long_press_keeps_the_drag_and_runs_no_press() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let (held, moves) = (Rc::clone(&log), Rc::clone(&log));
    let mut harness = harness(scroller(
        &offset,
        target(&log)
            .on_long_press(move |at| say(&held, format!("long {} {}", at.x, at.y)))
            .on_pointer_move(move |at| say(&moves, format!("move {} {}", at.x, at.y))),
    ));
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(499));
    assert!(lines(&log).is_empty());
    harness
        .app()
        .next_deadline()
        .expect("the long press is due");
    harness.advance(Duration::from_millis(1));
    moved(&mut harness, finger(1), at(50.0, 80.0));
    up(&mut harness, finger(1), at(50.0, 80.0));
    assert_eq!(lines(&log), ["down", "long 50 50", "move 50 80", "up"]);
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn a_long_press_takes_the_time_the_app_was_told() {
    let log = Log::default();
    let held = Rc::clone(&log);
    let content = target(&log).on_long_press(move |_| say(&held, "long"));
    let mut harness = harness(scroller(&RwSignal::new(0.0), content));
    let mut rest = |told: Duration, early: Duration, then: Duration| {
        harness.app().set_long_press_time(told);
        down(&mut harness, finger(1), at(50.0, 50.0));
        let app = harness.app();
        let due = app.next_deadline().map(|due| due - app.now());
        assert_eq!(due, Some(told.min(Duration::from_millis(100))));
        harness.advance(early);
        assert!(lines(&log).is_empty(), "{told:?}");
        let waits = harness.app().next_deadline().is_some();
        assert_eq!(waits, told < Duration::MAX);
        harness.advance(then);
        let heard = lines(&log);
        cancel(&mut harness, finger(1));
        lines(&log);
        heard
    };
    let step = Duration::from_millis(1);
    for told in [1500, 50] {
        let told = Duration::from_millis(told);
        assert_eq!(rest(told, told - step, step), ["down", "long"]);
    }
    let hour = Duration::from_secs(3600);
    assert!(rest(Duration::MAX, hour, step).is_empty());
}

#[test]
fn the_time_of_a_long_press_holds_for_every_surface() {
    let mut harness = harness(panel());
    let app = harness.app();
    let open = |app: &mut App| {
        let attributes = WindowAttributes::new().size(Size::new(200.0, 200.0));
        let content = || panel().width(px(100.0)).height(px(100.0));
        app.open_surface(attributes, move || content().on_long_press(|_| {}))
            .id()
    };
    let before = open(app);
    app.set_long_press_time(Duration::from_millis(40));
    let after = open(app);
    for surface in [before, after] {
        let mut surface = app.surface_mut(surface).expect("it is open");
        surface.frame();
        surface.handle_event(InputEvent::PointerDown {
            position: at(50.0, 50.0),
            button: PointerButton::Primary,
            pointer: finger(1),
        });
        let due = surface.next_deadline().map(|due| due - surface.now());
        assert_eq!(due, Some(Duration::from_millis(40)));
        surface.handle_event(InputEvent::PointerCancelled { pointer: finger(1) });
    }
}

#[test]
fn a_finger_that_moves_or_lifts_early_makes_no_long_press() {
    let log = Log::default();
    let held = Rc::clone(&log);
    let mut harness = harness(
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_long_press(move |_| say(&held, "long")),
    );
    down(&mut harness, finger(1), at(50.0, 50.0));
    moved(&mut harness, finger(1), at(70.0, 50.0));
    harness.advance(Duration::from_secs(1));
    up(&mut harness, finger(1), at(70.0, 50.0));
    down(&mut harness, finger(1), at(50.0, 50.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_secs(1));
    assert!(lines(&log).is_empty());
}

#[test]
fn a_long_press_opens_the_context_menu_and_presses_nothing() {
    let log = Log::default();
    let menu = Rc::clone(&log);
    let mut harness =
        harness(target(&log).on_context_menu(move |at| say(&menu, format!("menu {}", at.x))));
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(500));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["down", "cancel", "menu 50"]);
}

/// Rests a finger for a second and lifts it, and returns what it felt while it
/// rested and when it was lifted.
fn felt(content: impl IntoElement) -> [Option<Haptic>; 2] {
    let mut harness = harness(content);
    down(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(harness.app().take_haptic(), None);
    harness.advance(Duration::from_millis(500));
    let rested = harness.app().take_haptic();
    harness.advance(Duration::from_millis(500));
    assert_eq!(harness.app().take_haptic(), None, "once for each press");
    up(&mut harness, finger(1), at(50.0, 50.0));
    [rested, harness.app().take_haptic()]
}

#[test]
fn a_finger_feels_a_long_press_once_when_something_takes_it() {
    let log = Log::default();
    let press = Some(Haptic::LongPress);
    let source = || target(&log).drag_source(|| 7_u32);
    assert_eq!(felt(target(&log).on_long_press(|_| {})), [press, None]);
    assert_eq!(felt(target(&log).on_context_menu(|_| {})), [press, None]);
    let later = source().on_context_menu(|_| {});
    assert_eq!(felt(later), [None, press], "the menu opens at the end");
    assert_eq!(felt(target(&log)), [None, None]);
    assert_eq!(felt(source()), [None, None]);
    let off = target(&log).on_long_press(|_| {}).disabled(|| true);
    assert_eq!(felt(off), [None, None]);
}

#[test]
fn a_drag_that_a_rested_finger_starts_opens_no_menu_to_feel() {
    let source = target(&Log::default()).drag_source(|| 7_u32);
    let mut harness = harness(source.on_context_menu(|_| {}));
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(500));
    moved(&mut harness, finger(1), at(50.0, 90.0));
    up(&mut harness, finger(1), at(50.0, 90.0));
    assert_eq!(harness.app().take_haptic(), None);
}

#[test]
fn only_a_finger_on_the_screen_feels_a_long_press() {
    let log = Log::default();
    let menu = Rc::clone(&log);
    let mut harness = harness(
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .focusable()
            .on_context_menu(move |_| say(&menu, "menu")),
    );
    harness.press_key(Key::Tab);
    harness.press_key(Key::ContextMenu);
    harness.event(InputEvent::PointerDown {
        position: at(50.0, 50.0),
        button: PointerButton::Secondary,
        pointer: Pointer::MOUSE,
    });
    assert_eq!(lines(&log), ["menu", "menu"]);
    harness.event(InputEvent::PointerUp {
        position: at(50.0, 50.0),
        button: PointerButton::Secondary,
        pointer: Pointer::MOUSE,
    });
    harness.button_down(at(50.0, 50.0));
    harness.advance(Duration::from_secs(1));
    harness.button_up(at(50.0, 50.0));
    let mut touchpad = finger(1);
    touchpad.on_touchpad = true;
    down(&mut harness, touchpad, at(50.0, 50.0));
    harness.advance(Duration::from_secs(1));
    up(&mut harness, touchpad, at(50.0, 50.0));
    harness.event(InputEvent::PointerHandedOver {
        position: at(50.0, 50.0),
        pointer: finger(2),
    });
    harness.advance(Duration::from_secs(1));
    up(&mut harness, finger(2), at(50.0, 50.0));
    assert!(lines(&log).is_empty());
    assert_eq!(harness.app().take_haptic(), None);
}

#[test]
fn the_effect_that_a_long_press_asks_for_takes_the_place_of_its_own() {
    let log = Log::default();
    let refuses = target(&log).on_long_press(|_| {
        window::haptic(Haptic::Tick);
        window::haptic(Haptic::Reject);
    });
    assert_eq!(felt(refuses), [Some(Haptic::Reject), None]);
    let refuses = target(&log).on_context_menu(|_| window::haptic(Haptic::Reject));
    assert_eq!(felt(refuses), [Some(Haptic::Reject), None]);
}

#[test]
fn a_rested_finger_picks_up_a_drag_source_instead_of_scrolling() {
    let offset = RwSignal::new(0.0);
    let ended = Rc::new(Cell::new(None));
    let end = Rc::clone(&ended);
    let mut harness = harness(scroller(
        &offset,
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .drag_source(|| 7_u32)
            .on_drag_end(move |dropped| end.set(Some(dropped))),
    ));
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(500));
    moved(&mut harness, finger(1), at(50.0, 90.0));
    up(&mut harness, finger(1), at(50.0, 90.0));
    assert_eq!((offset.get(), ended.get()), (0.0, Some(false)));
}

#[test]
fn losing_the_focus_drops_every_finger() {
    let log = Log::default();
    let mut harness = harness(target(&log));
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.event(InputEvent::WindowFocus(false));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["down", "cancel"]);
}

#[test]
fn the_mouse_takes_the_press_from_a_finger_and_ignores_it_meanwhile() {
    let log = Log::default();
    let mut harness = harness(target(&log));
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.move_to(at(250.0, 250.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["down", "press", "up"]);

    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.event(InputEvent::pointer_down(
        at(60.0, 60.0),
        PointerButton::Primary,
    ));
    up(&mut harness, finger(1), at(50.0, 50.0));
    harness.button_up(at(60.0, 60.0));
    assert_eq!(
        lines(&log),
        ["down", "cancel", "hover true", "down", "press", "up"]
    );
}

fn gestures(log: &Rc<RefCell<Vec<GestureEvent>>>) -> impl FnMut(GestureEvent) + 'static {
    let log = Rc::clone(log);
    move |event| log.borrow_mut().push(event)
}

#[test]
fn two_fingers_pinch_around_their_middle_and_end_the_press() {
    let (log, steps) = (Log::default(), Rc::default());
    let mut harness = harness(target(&log).on_gesture(gestures(&steps)));
    down(&mut harness, finger(1), at(40.0, 50.0));
    down(&mut harness, finger(2), at(60.0, 50.0));
    moved(&mut harness, finger(2), at(80.0, 50.0));
    up(&mut harness, finger(2), at(80.0, 50.0));
    up(&mut harness, finger(1), at(40.0, 50.0));
    assert_eq!(lines(&log), ["down", "cancel"]);
    let steps = steps.borrow();
    let told: Vec<_> = steps
        .iter()
        .map(|step| (step.phase, step.position, step.scale, step.delta))
        .collect();
    assert_eq!(
        told,
        [
            (GesturePhase::Started, at(50.0, 50.0), 1.0, at(0.0, 0.0)),
            (GesturePhase::Changed, at(60.0, 50.0), 2.0, at(10.0, 0.0)),
            (GesturePhase::Ended, at(60.0, 50.0), 1.0, at(0.0, 0.0)),
        ]
    );
}

#[test]
fn the_finger_a_gesture_leaves_behind_scrolls_on() {
    let offset = RwSignal::new(0.0);
    let steps = Rc::default();
    let mut harness = harness(scroller(
        &offset,
        panel()
            .width(px(200.0))
            .height(px(200.0))
            .on_gesture(gestures(&steps)),
    ));
    down(&mut harness, finger(1), at(50.0, 100.0));
    moved(&mut harness, finger(1), at(50.0, 82.0));
    down(&mut harness, finger(2), at(100.0, 82.0));
    moved(&mut harness, finger(1), at(50.0, 70.0));
    assert_eq!(offset.get(), 10.0, "the gesture takes the fingers");
    cancel(&mut harness, finger(2));
    assert_eq!(
        steps.borrow().last().map(|step: &GestureEvent| step.phase),
        Some(GesturePhase::Cancelled)
    );
    moved(&mut harness, finger(1), at(50.0, 52.0));
    assert_eq!(offset.get(), 20.0);
}

#[test]
fn a_touchpad_gesture_stays_with_the_node_it_started_over() {
    let steps = Rc::default();
    let mut harness = harness(
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_gesture(gestures(&steps)),
    );
    harness.move_to(at(30.0, 40.0));
    harness.event(InputEvent::Pinch {
        phase: GesturePhase::Started,
        scale: 1.0,
    });
    harness.move_to(at(250.0, 250.0));
    harness.event(InputEvent::Pinch {
        phase: GesturePhase::Changed,
        scale: 1.5,
    });
    harness.event(InputEvent::Pinch {
        phase: GesturePhase::Ended,
        scale: 1.0,
    });
    harness.event(InputEvent::Pan {
        phase: GesturePhase::Started,
        delta: at(1.0, 1.0),
    });
    let steps = steps.borrow();
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[0].position, at(30.0, 40.0));
    assert_eq!(steps[1].scale, 1.5);
}

#[test]
fn a_pen_hovers_presses_and_names_its_end() {
    let log = Log::default();
    let kinds = Rc::clone(&log);
    let mut harness = harness(target(&log).on_button_down(move |event| {
        say(
            &kinds,
            format!("{:?} {:?}", event.pointer.kind, event.pointer.pressure),
        );
        Handled::No
    }));
    let tip = Pointer::pen(PointerId(3)).with_pressure(0.5);
    let eraser = Pointer::eraser(PointerId(4));
    moved(&mut harness, tip, at(50.0, 50.0));
    down(&mut harness, tip, at(50.0, 50.0));
    cancel(&mut harness, tip);
    harness.event(InputEvent::PointerLeft { pointer: tip });
    assert_eq!(
        lines(&log),
        [
            "hover true",
            "Pen Some(0.5)",
            "down",
            "cancel",
            "hover false"
        ]
    );
    moved(&mut harness, eraser, at(50.0, 50.0));
    down(&mut harness, eraser, at(50.0, 50.0));
    up(&mut harness, eraser, at(50.0, 50.0));
    assert_eq!(
        lines(&log),
        ["hover true", "Eraser None", "down", "press", "up"]
    );
    assert_eq!(eraser.kind, PointerKind::Eraser);
}

#[test]
fn a_secondary_release_reaches_the_node_that_took_its_press() {
    let log = Log::default();
    let node = |name: &'static str, takes: bool| {
        let (pressed, released) = (Rc::clone(&log), Rc::clone(&log));
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_button_down(move |event| {
                say(&pressed, format!("{name} down {:?}", event.button));
                if takes { Handled::Yes } else { Handled::No }
            })
            .on_button_up(move |event| say(&released, format!("{name} up {:?}", event.button)))
    };
    let mut harness = Harness::new(300.0, 300.0, 1.0, || {
        panel().row().child(node("a", true)).child(node("b", false))
    });
    harness.frame();
    let press = |harness: &mut Harness, button, x| {
        harness.event(InputEvent::pointer_down(at(x, 50.0), button));
    };
    press(&mut harness, PointerButton::Primary, 50.0);
    press(&mut harness, PointerButton::Secondary, 50.0);
    harness.button_up(at(50.0, 50.0));
    harness.event(InputEvent::pointer_left());
    harness.move_to(at(150.0, 50.0));
    harness.event(InputEvent::pointer_up(
        at(150.0, 50.0),
        PointerButton::Secondary,
    ));
    assert_eq!(
        lines(&log),
        [
            "a down Primary",
            "a down Secondary",
            "a up Primary",
            "a up Secondary"
        ]
    );
    press(&mut harness, PointerButton::Secondary, 150.0);
    harness.event(InputEvent::pointer_up(
        at(150.0, 50.0),
        PointerButton::Secondary,
    ));
    assert_eq!(lines(&log), ["b down Secondary"]);
}

#[test]
fn a_view_scrolls_under_a_finger_whose_row_was_replaced() {
    let offset = RwSignal::new(0.0);
    let row = RwSignal::new(0_u32);
    let rows = row.clone();
    let mut harness = harness(scroller(
        &offset,
        for_each(
            move || vec![rows.get()],
            |row| *row,
            |_| panel().width(px(100.0)).height(px(100.0)),
        ),
    ));
    down(&mut harness, finger(1), at(50.0, 90.0));
    row.set(1);
    harness.frame();
    moved(&mut harness, finger(1), at(70.0, 90.0));
    moved(&mut harness, finger(1), at(70.0, 72.0));
    assert_eq!(offset.get(), 10.0);
    cancel(&mut harness, finger(1));

    down(&mut harness, finger(1), at(50.0, 90.0));
    row.set(2);
    harness.advance(Duration::from_millis(500));
    up(&mut harness, finger(1), at(50.0, 90.0));
}

#[test]
fn a_cancel_runs_no_release_handler() {
    let log = Log::default();
    let (released, ended) = (Rc::clone(&log), Rc::clone(&log));
    let mut harness = harness(
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_pointer_up(move |_| say(&released, "up"))
            .on_drag(move |step| {
                say(&ended, format!("{step:?}"));
                Handled::Yes
            }),
    );
    for pointer in [finger(1), Pointer::pen(PointerId(3))] {
        down(&mut harness, pointer, at(50.0, 50.0));
        cancel(&mut harness, pointer);
        assert_eq!(lines(&log), ["Ended"], "{:?}", pointer.kind);
    }
}

/// A row of a list, which writes its name when it is pressed or held.
fn row(log: &Log, name: u32) -> Element<Panel> {
    let (press, menu) = (Rc::clone(log), Rc::clone(log));
    panel()
        .width(px(200.0))
        .height(px(60.0))
        .shrink(0.0)
        .on_press(move || say(&press, format!("press {name}")))
        .on_context_menu(move |_| say(&menu, format!("menu {name}")))
}

/// A list a finger scrolls, with a row for each of `rows`.
fn list(log: &Log, offset: &RwSignal<f32>, rows: &RwSignal<Vec<u32>>) -> Element<Panel> {
    let (log, rows) = (Rc::clone(log), rows.clone());
    scroller(
        offset,
        for_each(move || rows.get(), |row| *row, move |name| row(&log, name)).column(),
    )
}

#[test]
fn a_tap_presses_no_row_that_moved_in_under_the_finger() {
    for changed in [vec![9, 1, 2], vec![2]] {
        let log = Log::default();
        let offset = RwSignal::new(0.0);
        let rows = RwSignal::new(vec![1, 2]);
        let mut harness = harness(list(&log, &offset, &rows));
        down(&mut harness, finger(1), at(50.0, 30.0));
        rows.set(changed.clone());
        harness.advance(Duration::from_millis(50));
        up(&mut harness, finger(1), at(50.0, 30.0));
        assert!(lines(&log).is_empty(), "{changed:?}");

        rows.set(vec![1, 2]);
        harness.frame();
        down(&mut harness, finger(1), at(50.0, 30.0));
        rows.set(changed.clone());
        harness.frame();
        harness.advance(Duration::from_millis(500));
        up(&mut harness, finger(1), at(50.0, 30.0));
        assert!(lines(&log).is_empty(), "{changed:?} held");

        rows.set(vec![1, 2]);
        harness.frame();
        down(&mut harness, finger(1), at(50.0, 50.0));
        rows.set(changed);
        harness.frame();
        moved(&mut harness, finger(1), at(50.0, 32.0));
        assert_eq!(offset.get(), 10.0, "the list still scrolls");
        cancel(&mut harness, finger(1));
    }
}

#[test]
fn a_tap_ends_when_its_button_is_disabled_and_survives_a_new_label() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let (off, text) = (RwSignal::new(false), RwSignal::new(0_u32));
    let (disabled, texts) = (off.clone(), text.clone());
    let button = target(&log)
        .disabled(move || disabled.get())
        .child(for_each(
            move || vec![texts.get()],
            |text| *text,
            |_| panel().width(px(80.0)).height(px(80.0)),
        ));
    let mut harness = harness(scroller(&offset, button));
    down(&mut harness, finger(1), at(50.0, 50.0));
    text.set(1);
    harness.frame();
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["down", "press", "up"]);

    down(&mut harness, finger(1), at(50.0, 50.0));
    off.set(true);
    harness.frame();
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert!(lines(&log).is_empty());
}

#[test]
fn a_dialog_that_opens_under_a_finger_hears_nothing_of_it() {
    for held in [false, true] {
        let log = Log::default();
        let offset = RwSignal::new(0.0);
        let rows = RwSignal::new(vec![1]);
        let open = RwSignal::new(false);
        let dialog = Rc::clone(&log);
        let mut harness = harness(list(&log, &offset, &rows).overlay(
            open.clone(),
            smudge_core::element::Placement::Cover,
            move || {
                let delete = Rc::clone(&dialog);
                panel()
                    .width(px(300.0))
                    .height(px(300.0))
                    .trap_focus()
                    .on_press(move || say(&delete, "delete"))
            },
        ));
        down(&mut harness, finger(1), at(50.0, 30.0));
        open.set(true);
        harness.frame();
        harness.advance(Duration::from_millis(if held { 600 } else { 50 }));
        up(&mut harness, finger(1), at(50.0, 30.0));
        assert!(lines(&log).is_empty(), "held {held}");

        down(&mut harness, finger(1), at(50.0, 30.0));
        up(&mut harness, finger(1), at(50.0, 30.0));
        assert_eq!(lines(&log), ["delete"], "a tap on the dialog works");
    }
}

#[test]
fn a_dialog_beside_the_finger_ends_its_tap_and_its_scroll() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let rows = RwSignal::new(vec![1]);
    let open = RwSignal::new(false);
    let mut harness = harness(list(&log, &offset, &rows).overlay(
        open.clone(),
        smudge_core::element::Placement::Below,
        || panel().width(px(40.0)).height(px(20.0)).trap_focus(),
    ));
    for scrolls in [false, true] {
        down(&mut harness, finger(1), at(50.0, 30.0));
        open.set(true);
        harness.frame();
        let end = if scrolls { 10.0 } else { 30.0 };
        moved(&mut harness, finger(1), at(50.0, end));
        up(&mut harness, finger(1), at(50.0, end));
        assert!(lines(&log).is_empty());
        assert_eq!(offset.get(), 0.0);
        open.set(false);
        harness.frame();
    }
    down(&mut harness, finger(1), at(50.0, 30.0));
    up(&mut harness, finger(1), at(50.0, 30.0));
    assert_eq!(lines(&log), ["press 1"]);
}

#[test]
fn a_view_disabled_under_the_finger_leaves_the_scroll_to_the_one_around_it() {
    let (outer, inner) = (RwSignal::new(0.0), RwSignal::new(0.0));
    let off = RwSignal::new(false);
    let disabled = off.clone();
    let mut harness = harness(scroller(
        &outer,
        scroller(&inner, panel()).disabled(move || disabled.get()),
    ));
    down(&mut harness, finger(1), at(50.0, 90.0));
    off.set(true);
    harness.frame();
    moved(&mut harness, finger(1), at(50.0, 72.0));
    assert_eq!((outer.get(), inner.get()), (10.0, 0.0));
}

#[test]
fn a_finger_that_moved_away_and_back_presses_nothing() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut list = harness(scroller(&offset, target(&log)));
    down(&mut list, finger(1), at(20.0, 50.0));
    moved(&mut list, finger(1), at(50.0, 50.0));
    up(&mut list, finger(1), at(50.0, 50.0));
    assert!(lines(&log).is_empty(), "nothing scrolls sideways");
    down(&mut list, finger(1), at(20.0, 50.0));
    up(&mut list, finger(1), at(50.0, 50.0));
    assert!(lines(&log).is_empty(), "the lift itself was the move");

    let mut still = harness(target(&log));
    down(&mut still, finger(1), at(20.0, 50.0));
    moved(&mut still, finger(1), at(50.0, 50.0));
    moved(&mut still, finger(1), at(20.0, 50.0));
    up(&mut still, finger(1), at(20.0, 50.0));
    assert_eq!(lines(&log), ["down", "up"]);
    down(&mut still, finger(1), at(20.0, 50.0));
    up(&mut still, finger(1), at(20.0, 50.0));
    assert_eq!(lines(&log), ["down", "press", "up"]);
}

/// Two boxes side by side that write their names and what they hear.
fn pair(log: &Log) -> Harness {
    let node = |name: &'static str| {
        let (press, moves, cancelled) = (Rc::clone(log), Rc::clone(log), Rc::clone(log));
        let (pressed, released, hover) = (Rc::clone(log), Rc::clone(log), Rc::clone(log));
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_press(move || say(&press, format!("{name} press")))
            .on_pointer_move(move |_| say(&moves, format!("{name} move")))
            .on_pointer_cancel(move || say(&cancelled, format!("{name} cancel")))
            .on_button_down(move |event| {
                if event.button == PointerButton::Primary {
                    return Handled::No;
                }
                say(&pressed, format!("{name} {:?} down", event.pointer.kind));
                Handled::Yes
            })
            .on_button_up(move |event| {
                say(&released, format!("{name} {:?} up", event.pointer.kind));
            })
            .on_hover(move |inside| say(&hover, format!("{name} hover {inside}")))
    };
    let mut harness = Harness::new(300.0, 300.0, 1.0, || {
        panel().row().child(node("a")).child(node("b"))
    });
    harness.frame();
    harness
}

#[test]
fn a_press_stays_with_the_pointer_that_made_it() {
    let log = Log::default();
    let mut harness = pair(&log);
    let pen = Pointer::pen(PointerId(3));
    let secondary = |position, pointer| InputEvent::PointerDown {
        position,
        button: PointerButton::Secondary,
        pointer,
    };
    harness.move_to(at(50.0, 50.0));
    harness.button_down(at(50.0, 50.0));
    lines(&log);

    harness.event(secondary(at(150.0, 50.0), pen));
    moved(&mut harness, pen, at(160.0, 50.0));
    assert_eq!(lines(&log), ["b Pen down"], "the capture hears no pen");
    harness.event(secondary(at(50.0, 50.0), Pointer::MOUSE));
    cancel(&mut harness, pen);
    assert_eq!(lines(&log), ["a Mouse down", "b cancel"]);
    harness.event(InputEvent::pointer_up(
        at(50.0, 50.0),
        PointerButton::Secondary,
    ));
    harness.button_up(at(50.0, 50.0));
    assert_eq!(lines(&log), ["a Mouse up", "a press"]);
}

#[test]
fn a_release_of_another_pointer_leaves_the_press_held() {
    let log = Log::default();
    let mut harness = pair(&log);
    let pen = Pointer::pen(PointerId(3));
    down(&mut harness, pen, at(50.0, 50.0));
    harness.button_up(at(50.0, 50.0));
    assert!(!lines(&log).contains(&"a press".to_owned()));
    up(&mut harness, pen, at(50.0, 50.0));
    assert_eq!(lines(&log), ["a press"]);
}

#[test]
fn hover_ends_only_when_the_pointer_it_follows_leaves() {
    let log = Log::default();
    let mut harness = pair(&log);
    let pen = Pointer::pen(PointerId(3));
    moved(&mut harness, pen, at(50.0, 50.0));
    harness.move_to(at(150.0, 50.0));
    lines(&log);
    harness.event(InputEvent::PointerLeft { pointer: pen });
    assert!(lines(&log).is_empty(), "the mouse still hovers");
    harness.event(InputEvent::pointer_left());
    assert_eq!(lines(&log), ["b hover false"]);
}

#[test]
fn the_wheel_stays_where_the_mouse_is_while_another_pointer_presses() {
    let log = Log::default();
    let node = |name: &'static str| {
        let log = Rc::clone(&log);
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_press(|| {})
            .on_wheel(move |_| {
                say(&log, name);
                Handled::Yes
            })
    };
    let mut harness = Harness::new(300.0, 300.0, 1.0, || {
        panel().row().child(node("a")).child(node("b"))
    });
    harness.frame();
    let wheel = |harness: &mut Harness| {
        harness.event(InputEvent::Wheel {
            delta: at(0.0, 10.0),
        });
        lines(&log)
    };
    harness.move_to(at(50.0, 50.0));
    harness.button_down(at(50.0, 50.0));
    harness.event(InputEvent::PointerDown {
        position: at(150.0, 50.0),
        button: PointerButton::Secondary,
        pointer: Pointer::pen(PointerId(3)),
    });
    assert_eq!(wheel(&mut harness), ["a"]);
    harness.button_up(at(50.0, 50.0));

    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.move_to(at(150.0, 50.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(wheel(&mut harness), ["b"]);

    let pen = Pointer::pen(PointerId(3));
    let press = |harness: &mut Harness, pointer| {
        harness.event(InputEvent::PointerDown {
            position: at(50.0, 50.0),
            button: PointerButton::Primary,
            pointer,
        });
    };
    harness.move_to(at(50.0, 50.0));
    press(&mut harness, pen);
    moved(&mut harness, Pointer::pen(PointerId(4)), at(150.0, 50.0));
    assert_eq!(wheel(&mut harness), ["a"], "another pen has no wheel");
    harness.move_to(at(150.0, 50.0));
    assert_eq!(wheel(&mut harness), ["b"], "a pen holds a press on a");
    harness.event(InputEvent::PointerUp {
        position: at(50.0, 50.0),
        button: PointerButton::Primary,
        pointer: pen,
    });
    assert_eq!(wheel(&mut harness), ["b"], "the mouse is still there");
    moved(&mut harness, pen, at(50.0, 50.0));
    assert_eq!(wheel(&mut harness), ["a"], "the pen hovers now");
    press(&mut harness, pen);
    harness.move_to(at(150.0, 50.0));
    press(&mut harness, Pointer::MOUSE);
    assert_eq!(wheel(&mut harness), ["a"], "the mouse took the press");
}

#[test]
fn a_press_of_the_mouse_disarms_a_waiting_finger() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mouse = Rc::clone(&log);
    let mut harness = Harness::new(300.0, 300.0, 1.0, || {
        panel()
            .row()
            .child(scroller(&offset, target(&log)))
            .child(target(&mouse))
    });
    harness.frame();
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.button_down(at(250.0, 50.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["hover true", "down"]);
    harness.button_up(at(250.0, 50.0));
    assert_eq!(lines(&log), ["press", "up"]);

    down(&mut harness, finger(1), at(50.0, 90.0));
    harness.button_down(at(250.0, 50.0));
    moved(&mut harness, finger(1), at(50.0, 72.0));
    assert_eq!(offset.get(), 10.0, "it still scrolls");
}

#[test]
fn deadlines_and_flings_ignore_the_clock_of_the_device() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(
        &offset,
        target(&log).on_long_press({
            let log = Rc::clone(&log);
            move |_| say(&log, "long")
        }),
    ));
    let ahead = harness.app().now() + Duration::from_secs(1);
    let sample = |millis| finger(1).with_time(ahead + Duration::from_millis(millis));
    down(&mut harness, sample(0), at(50.0, 90.0));
    harness.advance(Duration::from_millis(500));
    assert_eq!(lines(&log), ["down", "long"]);
    cancel(&mut harness, sample(500));

    down(&mut harness, sample(600), at(50.0, 90.0));
    for step in 1..=4 {
        moved(
            &mut harness,
            sample(600 + step * 10),
            at(50.0, 90.0 - 10.0 * step as f32),
        );
    }
    up(&mut harness, sample(640), at(50.0, 50.0));
    let lifted = offset.get();
    harness.frame();
    harness.advance(Duration::from_millis(16));
    assert!(offset.get() > lifted + 10.0, "it moves at once");
}

/// Lifts a finger after `path`, whose places come so many milliseconds after
/// one another, and returns how far the content went on its own.
fn thrown(path: &[(u64, f32)], pause: u64, timed: bool) -> f32 {
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, panel()));
    let began = harness.app().now();
    let mut passed = 0;
    let stamp = |passed| {
        if timed {
            finger(1).with_time(began + Duration::from_millis(passed))
        } else {
            finger(1)
        }
    };
    let mut y = 1000.0;
    down(&mut harness, stamp(0), at(50.0, 100.0));
    for &(after, step) in path {
        passed += after;
        y -= step;
        harness.advance(Duration::from_millis(after));
        moved(&mut harness, stamp(passed), at(50.0, y - 900.0));
    }
    harness.advance(Duration::from_millis(pause));
    up(&mut harness, stamp(passed + pause), at(50.0, y - 900.0));
    let lifted = offset.get();
    harness.frame();
    for _ in 0..300 {
        harness.advance(Duration::from_millis(16));
    }
    offset.get() - lifted
}

#[test]
fn steady_moves_throw_the_content_as_far_however_rare_they_are() {
    for timed in [true, false] {
        let dense = thrown(&[(10, 4.0); 20], 0, timed);
        let sparse = thrown(&[(50, 20.0); 4], 0, timed);
        assert!(dense > 20.0, "it goes on, was {dense}");
        assert!(
            (dense - sparse).abs() < 1.0,
            "timed {timed}: {dense} and {sparse}"
        );
        assert_eq!(thrown(&[(10, 4.0); 20], 45, timed), 0.0);
        assert_eq!(thrown(&[(50, 20.0); 4], 60, timed), 0.0);
    }
}

#[test]
fn a_finger_that_speeds_up_throws_no_farther_than_at_its_last_speed() {
    for timed in [true, false] {
        for path in [vec![4.0, 8.0, 12.0], vec![2.0, 4.0, 6.0, 8.0, 10.0, 12.0]] {
            let faster: Vec<_> = path.into_iter().map(|step| (16, step)).collect();
            let reached = thrown(&[(16, 12.0); 8], 0, timed);
            let thrown = thrown(&faster, 0, timed);
            assert!(
                (reached * 0.8..reached * 1.01).contains(&thrown),
                "timed {timed}: {thrown} of {reached}"
            );
        }
    }
}

#[test]
fn a_finger_that_rested_first_is_thrown_as_far() {
    for timed in [true, false] {
        let steady = thrown(&[(10, 6.0); 20], 0, timed);
        let mut path = vec![(300, 6.0)];
        path.extend([(10, 6.0); 4]);
        let rested = thrown(&path, 0, timed);
        assert!(
            (rested - steady).abs() < steady * 0.05,
            "timed {timed}: {rested} is far from {steady}"
        );
    }
}

#[test]
fn a_finger_whose_later_samples_bring_their_own_time_is_thrown_too() {
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, panel()));
    harness.advance(Duration::from_secs(1));
    let behind = harness.app().now() - Duration::from_millis(900);
    down(&mut harness, finger(1), at(50.0, 100.0));
    for step in 1..=5_u8 {
        let time = behind + Duration::from_millis(u64::from(step) * 10);
        let position = at(50.0, 100.0 - f32::from(step) * 10.0);
        moved(&mut harness, finger(1).with_time(time), position);
    }
    let lifted = finger(1).with_time(behind + Duration::from_millis(50));
    up(&mut harness, lifted, at(50.0, 50.0));
    assert!(harness.app().is_animating());
}

#[test]
fn moves_that_arrive_together_after_a_stall_throw_no_farther() {
    let steady = thrown(&[(10, 2.0); 20], 0, false);
    let mut stalled = vec![(10, 2.0); 14];
    stalled.extend([(50, 2.0), (1, 2.0), (1, 2.0), (1, 2.0), (1, 2.0), (1, 2.0)]);
    let late = thrown(&stalled, 0, false);
    assert!(
        (late - steady).abs() < steady * 0.2,
        "{late} is far from {steady}"
    );
}

#[test]
fn a_flick_after_a_pause_is_as_fast_as_one_from_rest() {
    let flick = [(8, 1.0), (8, 3.0), (8, 6.0), (8, 9.0)];
    for timed in [true, false] {
        for still in [41, 45, 60] {
            let mut path = vec![(8, 2.0); 12];
            path.push((still, 0.5));
            path.extend(flick);
            let after_pause = thrown(&path, 0, timed);
            let mut path = vec![(still, 0.5)];
            path.extend(flick);
            let from_rest = thrown(&path, 0, timed);
            assert!(
                after_pause > from_rest * 0.95,
                "timed {timed}, {still} ms: {after_pause} and {from_rest}"
            );
        }
    }
}

#[test]
fn dense_moves_that_arrive_a_little_late_keep_their_speed() {
    let steady = thrown(&[(4, 6.0); 60], 0, false);
    let gaps = [5, 3, 3, 6, 3, 4];
    for end in 0..gaps.len() {
        let uneven: Vec<_> = (0..60 + end)
            .map(|at| (gaps[at % gaps.len()], 6.0))
            .collect();
        let late = thrown(&uneven, 0, false);
        assert!(
            (late - steady).abs() < steady * 0.2,
            "{end}: {late} is far from {steady}"
        );
    }
    let dense = thrown(&[(2, 3.0); 120], 0, false);
    assert!(
        (dense - steady).abs() < steady * 0.05,
        "{dense} is far from {steady}"
    );
}

#[test]
fn the_place_a_finger_is_lifted_at_scrolls_but_gives_no_speed() {
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, panel()));
    down(&mut harness, finger(1), at(50.0, 100.0));
    for step in 1..=20_u8 {
        harness.advance(Duration::from_millis(50));
        moved(
            &mut harness,
            finger(1),
            at(50.0, 100.0 - f32::from(step) * 0.5),
        );
    }
    harness.advance(Duration::from_millis(5));
    let before = offset.get();
    up(&mut harness, finger(1), at(50.0, 80.0));
    assert_eq!(offset.get() - before, 10.0);
    assert!(!harness.app().is_animating());
}

#[test]
fn an_offset_the_app_writes_during_a_fling_stays() {
    let offset = RwSignal::new(0.0);
    let mut harness = harness(scroller(&offset, panel()));
    let throw = |harness: &mut Harness| {
        down(harness, finger(1), at(50.0, 100.0));
        for step in 1..=5_u8 {
            harness.advance(Duration::from_millis(10));
            moved(harness, finger(1), at(50.0, 100.0 - f32::from(step) * 10.0));
        }
        up(harness, finger(1), at(50.0, 50.0));
        assert!(harness.app().is_animating());
    };
    throw(&mut harness);
    harness.advance(Duration::from_millis(16));
    let flung = offset.get();
    harness.advance(Duration::from_millis(16));
    assert!(offset.get() > flung);
    offset.set(0.0);
    harness.advance(Duration::from_millis(16));
    assert_eq!(offset.get(), 0.0);
    assert!(!harness.app().is_animating());

    throw(&mut harness);
    offset.set(0.0);
    harness.frame();
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn a_fling_goes_on_while_the_content_grows() {
    let offset = RwSignal::new(0.0);
    let length = RwSignal::new(1000.0);
    let (read, write, total) = (offset.clone(), offset.clone(), length.clone());
    let mut harness = harness(panel().width(px(200.0)).height(px(200.0)).on_pan(
        move || Rect::new(0.0, -read.get(), 0.0, total.get() - read.get()),
        move |step| write.update(|offset| *offset += step.y),
    ));
    down(&mut harness, finger(1), at(50.0, 100.0));
    for step in 1..=5_u8 {
        harness.advance(Duration::from_millis(10));
        moved(
            &mut harness,
            finger(1),
            at(50.0, 100.0 - f32::from(step) * 10.0),
        );
    }
    up(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(16));
    let before = offset.get();
    length.set(1500.0);
    harness.advance(Duration::from_millis(16));
    assert!(offset.get() > before);
}

#[test]
fn the_release_of_a_waiting_press_carries_its_own_sample() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let (pressed, released) = (Rc::clone(&log), Rc::clone(&log));
    let mut harness = harness(scroller(
        &offset,
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_button_down(move |event| {
                say(&pressed, format!("{:?}", event.pointer.pressure));
                Handled::Yes
            })
            .on_button_up(move |event| say(&released, format!("{:?}", event.pointer.pressure))),
    ));
    down(&mut harness, finger(1).with_pressure(0.8), at(50.0, 50.0));
    up(&mut harness, finger(1).with_pressure(0.0), at(50.0, 50.0));
    assert_eq!(lines(&log), ["Some(0.8)", "Some(0.0)"]);
}

#[test]
fn a_held_drag_source_opens_its_menu_only_when_it_was_not_dragged() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let (menu, dragged) = (Rc::clone(&log), Rc::clone(&log));
    let mut harness = harness(scroller(
        &offset,
        target(&log)
            .drag_source(|| 7_u32)
            .on_drag_end(move |_| say(&dragged, "dragged"))
            .on_context_menu(move |at| say(&menu, format!("menu {}", at.x))),
    ));
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(500));
    assert_eq!(lines(&log), ["down"]);
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert_eq!(lines(&log), ["cancel", "menu 50"]);

    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(500));
    moved(&mut harness, finger(1), at(50.0, 80.0));
    up(&mut harness, finger(1), at(50.0, 80.0));
    let heard = lines(&log);
    assert!(heard.contains(&"dragged".to_owned()), "{heard:?}");
    assert!(!heard.contains(&"menu 50".to_owned()), "{heard:?}");
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn fingers_on_two_nodes_pinch_the_one_around_both() {
    for swapped in [false, true] {
        let (outer, inner) = (Rc::default(), Rc::default());
        let mut harness = harness(
            panel()
                .row()
                .on_gesture(gestures(&outer))
                .child(panel().width(px(100.0)).height(px(100.0)))
                .child(
                    panel()
                        .width(px(100.0))
                        .height(px(100.0))
                        .on_gesture(gestures(&inner)),
                ),
        );
        let (first, second) = if swapped {
            (150.0, 50.0)
        } else {
            (50.0, 150.0)
        };
        down(&mut harness, finger(1), at(first, 50.0));
        down(&mut harness, finger(2), at(second, 50.0));
        assert_eq!((outer.borrow().len(), inner.borrow().len()), (1, 0));
    }
}

#[test]
fn a_handed_over_finger_joins_a_pinch() {
    let steps = Rc::default();
    let mut harness = harness(
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .on_gesture(gestures(&steps)),
    );
    down(&mut harness, finger(1), at(20.0, 50.0));
    harness.event(InputEvent::PointerHandedOver {
        position: at(40.0, 50.0),
        pointer: finger(2),
    });
    moved(&mut harness, finger(2), at(60.0, 50.0));
    let scales: Vec<_> = steps
        .borrow()
        .iter()
        .map(|step: &GestureEvent| step.scale)
        .collect();
    assert_eq!(scales, [1.0, 2.0]);
}

#[test]
fn a_gesture_ends_when_its_node_is_disabled() {
    let steps: Rc<RefCell<Vec<GestureEvent>>> = Rc::default();
    let off = RwSignal::new(false);
    let disabled = off.clone();
    let mut harness = harness(
        panel()
            .width(px(100.0))
            .height(px(100.0))
            .disabled(move || disabled.get())
            .on_gesture(gestures(&steps)),
    );
    let phases = || -> Vec<GesturePhase> { steps.take().iter().map(|step| step.phase).collect() };
    down(&mut harness, finger(1), at(20.0, 50.0));
    down(&mut harness, finger(2), at(40.0, 50.0));
    off.set(true);
    harness.frame();
    for x in [60.0, 70.0] {
        moved(&mut harness, finger(2), at(x, 50.0));
    }
    assert_eq!(phases(), [GesturePhase::Started, GesturePhase::Cancelled]);

    off.set(false);
    harness.frame();
    harness.move_to(at(50.0, 50.0));
    let pinch = |phase| InputEvent::Pinch { phase, scale: 1.1 };
    harness.event(pinch(GesturePhase::Started));
    off.set(true);
    harness.frame();
    for _ in 0..2 {
        harness.event(pinch(GesturePhase::Changed));
    }
    assert_eq!(phases(), [GesturePhase::Started, GesturePhase::Cancelled]);
}

#[test]
fn a_node_that_keeps_its_drag_takes_a_finger_from_the_scrolling() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let drags = Rc::clone(&log);
    let mut harness = harness(scroller(
        &offset,
        target(&log)
            .keep_pointer_drag()
            .on_pointer_move(move |at| say(&drags, format!("move {}", at.y))),
    ));
    down(&mut harness, finger(1), at(50.0, 50.0));
    moved(&mut harness, finger(1), at(50.0, 70.0));
    up(&mut harness, finger(1), at(50.0, 70.0));
    assert_eq!(lines(&log), ["down", "move 70", "up"]);
    assert_eq!(offset.get(), 0.0);
}

/// A box with a selection to drag, in content that a finger scrolls.
fn selecting(log: &Log, offset: &RwSignal<f32>) -> Harness {
    let (held, drags, read) = (Rc::clone(log), Rc::clone(log), offset.clone());
    harness(scroller(
        offset,
        panel().scroll_offset(move || at(0.0, read.get())).child(
            target(log)
                .height(px(400.0))
                .shrink(0.0)
                .keep_pointer_drag()
                .on_long_press(move |at| say(&held, format!("long {}", at.y)))
                .on_drag(move |step| {
                    if let Drag::Moved(at) = step {
                        say(&drags, format!("drag {}", at.y));
                    }
                    Handled::No
                }),
        ),
    ))
}

#[test]
fn the_second_tap_of_a_double_tap_is_a_long_press_at_once() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = selecting(&log, &offset);
    let tap = |harness: &mut Harness, y: f32| {
        down(harness, finger(1), at(50.0, y));
        up(harness, finger(1), at(50.0, y));
    };
    tap(&mut harness, 50.0);
    assert_eq!(lines(&log), ["down", "press", "up"]);
    harness.advance(Duration::from_millis(200));
    down(&mut harness, finger(1), at(50.0, 60.0));
    assert_eq!(lines(&log), ["down", "long 60"]);
    assert_eq!(harness.app().take_haptic(), None, "no finger rested");
    moved(&mut harness, finger(1), at(50.0, 90.0));
    up(&mut harness, finger(1), at(50.0, 90.0));
    assert_eq!(
        lines(&log),
        ["drag 90", "up"],
        "no press, and one long press"
    );
    assert_eq!(offset.get(), 0.0, "the drag scrolls nothing");

    tap(&mut harness, 50.0);
    assert_eq!(lines(&log), ["down", "press", "up"], "a new first tap");
    harness.advance(Duration::from_millis(301));
    tap(&mut harness, 50.0);
    assert_eq!(lines(&log), ["down", "press", "up"], "too late");
    tap(&mut harness, 151.0);
    assert_eq!(lines(&log), ["down", "press", "up"], "too far away");
}

#[test]
fn a_node_that_keeps_no_drag_hears_no_double_tap() {
    let log = Log::default();
    let held = Rc::clone(&log);
    let mut harness = harness(target(&log).on_long_press(move |_| say(&held, "long")));
    for _ in 0..2 {
        down(&mut harness, finger(1), at(50.0, 50.0));
        up(&mut harness, finger(1), at(50.0, 50.0));
    }
    assert_eq!(lines(&log), ["down", "press", "up", "down", "press", "up"]);
}

#[test]
fn a_drag_after_a_long_press_is_heard_again_when_the_content_scrolls() {
    let log = Log::default();
    let offset = RwSignal::new(0.0);
    let mut harness = selecting(&log, &offset);
    down(&mut harness, finger(1), at(50.0, 50.0));
    harness.advance(Duration::from_millis(500));
    moved(&mut harness, finger(1), at(50.0, 80.0));
    assert_eq!(lines(&log), ["down", "long 50", "drag 80"]);
    offset.set(30.0);
    harness.frame();
    assert_eq!(lines(&log), ["drag 110"]);
    up(&mut harness, finger(1), at(50.0, 80.0));
    lines(&log);
    offset.set(0.0);
    harness.frame();
    assert!(lines(&log).is_empty(), "nothing is dragged any more");
}

/// A widget that something outside of the app stands in for.
struct Slot(u8);

impl Widget for Slot {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

#[test]
fn a_widget_is_under_a_press_only_where_the_press_would_reach_it() {
    let (enabled, open) = (RwSignal::new(true), RwSignal::new(false));
    let (allows, shows) = (enabled.clone(), open.clone());
    let slot = Element::new(Slot(7))
        .width(px(100.0))
        .height(px(100.0))
        .disabled(move || !allows.get())
        .child(panel().width(px(20.0)).height(px(20.0)));
    let clip = panel()
        .width(px(100.0))
        .height(px(60.0))
        .overflow(Overflow::Clip)
        .child(slot);
    let menu = panel()
        .width(px(40.0))
        .height(px(40.0))
        .overlay(shows, Placement::Below, || {
            panel().width(px(40.0)).height(px(40.0))
        });
    let mut harness = harness(panel().child(clip).child(menu));
    let under = |harness: &mut Harness, x, y| {
        harness.frame();
        harness
            .app()
            .widget_under(at(x, y), PointerKind::Touch, |slot: &Slot| slot.0)
    };
    assert_eq!(under(&mut harness, 50.0, 50.0), Some(7));
    assert_eq!(under(&mut harness, 10.0, 10.0), None, "a child is above it");
    assert_eq!(under(&mut harness, 50.0, 80.0), None, "it is cut off there");
    assert_eq!(under(&mut harness, 120.0, 10.0), None, "beside it");
    enabled.set(false);
    assert_eq!(under(&mut harness, 50.0, 50.0), None, "it is disabled");
    enabled.set(true);
    open.set(true);
    assert_eq!(
        under(&mut harness, 50.0, 50.0),
        None,
        "this closes the popup"
    );
    open.set(false);
    assert_eq!(under(&mut harness, 50.0, 50.0), Some(7));
}

#[test]
fn a_dialog_keeps_a_reader_from_the_widgets_behind_it_only() {
    let [open, hidden] = [(); 2].map(|()| RwSignal::new(false));
    let (opens, hides) = (open.clone(), hidden.clone());
    let view = panel()
        .width(px(100.0))
        .height(px(10.0))
        .overflow(Overflow::Scroll)
        .child(panel().height(px(50.0)).shrink(0.0))
        .child(Element::new(Slot(7)).height(px(50.0)).shrink(0.0))
        .hidden(move || hides.get());
    let host = panel()
        .child(view)
        .overlay_in(Layer::Dialog, opens, Placement::Cover, || {
            panel().child(Element::new(Slot(8)))
        });
    let mut harness = harness(host);
    let mut reached = || {
        harness.frame();
        [7, 8].map(|number| {
            let app = harness.app();
            let found = app.find_widget(|slot: &Slot| slot.0 == number);
            assert!(
                found.is_none_or(|id| app.read_widget(id, |slot: &Slot| slot.0) == Some(number))
            );
            found.is_some()
        })
    };
    assert_eq!(reached(), [true, false], "it is only cut off");
    hidden.set(true);
    assert_eq!(reached(), [false, false]);
    hidden.set(false);
    open.set(true);
    assert_eq!(reached(), [false, true]);
    open.set(false);
    assert_eq!(reached(), [true, false]);
    hidden.set(true);
    assert_eq!(reached(), [false, false]);
}

#[test]
fn the_first_widget_in_the_order_of_the_app_is_found() {
    let group = panel()
        .child(panel().child(Element::new(Slot(1))))
        .child(Element::new(Slot(2)));
    let mut harness = harness(panel().child(group).child(Element::new(Slot(3))));
    let app = harness.app();
    let first = app.find_widget(|slot: &Slot| slot.0 != 0);
    let number = first.and_then(|id| app.read_widget(id, |slot: &Slot| slot.0));
    assert_eq!(number, Some(1));
}

#[test]
fn a_tooltip_keeps_a_press_from_the_widget_that_it_covers() {
    let slot = Element::new(Slot(7)).width(px(100.0)).height(px(100.0));
    let top = Rect::new(0.0, 0.0, 100.0, 10.0);
    let host = panel().child(slot).tooltip_at(
        move || Some(top),
        || panel().width(px(100.0)).height(px(20.0)),
    );
    let mut harness = harness(host);
    let under = |harness: &mut Harness| {
        [20.0, 80.0].map(|y| {
            let app = harness.app();
            app.widget_under(at(50.0, y), PointerKind::Touch, |slot: &Slot| slot.0)
        })
    };
    assert_eq!(under(&mut harness), [Some(7), Some(7)]);
    harness.move_to(at(50.0, 50.0));
    harness.frame();
    harness.advance(TOOLTIP_DELAY);
    harness.frame();
    assert_eq!(under(&mut harness), [None, Some(7)]);
}

#[test]
fn a_handed_over_finger_pans_once_it_moved_or_stopped_a_fling() {
    let offset = RwSignal::new(0.0);
    let content = panel().width(px(100.0)).height(px(100.0));
    let mut harness = harness(scroller(&offset, content));
    let hand = |harness: &mut Harness, id, y| {
        harness.event(InputEvent::PointerHandedOver {
            position: at(50.0, y),
            pointer: finger(id),
        });
    };
    hand(&mut harness, 1, 90.0);
    assert!(!harness.app().take_panning());
    for step in 1..=4_u8 {
        harness.advance(Duration::from_millis(10));
        let y = 90.0 - 20.0 * f32::from(step);
        moved(&mut harness, finger(1), at(50.0, y));
        assert!(harness.app().take_panning());
    }
    up(&mut harness, finger(1), at(50.0, 10.0));
    assert!(harness.app().take_panning(), "it did until now");
    assert!(!harness.app().take_panning());
    harness.advance(Duration::from_millis(20));
    hand(&mut harness, 2, 50.0);
    assert!(harness.app().take_panning(), "it holds what was moving");
}

#[test]
fn a_finger_that_moves_only_as_it_is_lifted_scrolled_too() {
    let offset = RwSignal::new(0.0);
    let content = panel().width(px(100.0)).height(px(100.0));
    let mut harness = harness(scroller(&offset, content));
    harness.event(InputEvent::PointerHandedOver {
        position: at(50.0, 90.0),
        pointer: finger(1),
    });
    assert!(!harness.app().take_panning());
    up(&mut harness, finger(1), at(50.0, 40.0));
    assert!(offset.get() > 0.0);
    assert!(harness.app().take_panning());
    assert!(!harness.app().take_panning());
}

#[test]
fn a_pen_that_is_handed_over_leaves_the_next_finger_its_press() {
    let log = Log::default();
    let mut harness = harness(target(&log));
    let pen = Pointer::pen(PointerId(3));
    harness.event(InputEvent::PointerHandedOver {
        position: at(50.0, 50.0),
        pointer: pen,
    });
    up(&mut harness, pen, at(50.0, 50.0));
    assert!(!lines(&log).contains(&String::from("press")));
    down(&mut harness, finger(1), at(50.0, 50.0));
    up(&mut harness, finger(1), at(50.0, 50.0));
    assert!(lines(&log).contains(&String::from("press")));
}

#[test]
fn a_disabled_cover_and_one_that_fades_out_keep_a_press_from_the_widget_below() {
    let [covered, open, noted] = [(); 3].map(|()| RwSignal::new(false));
    let (covers, opens, notes) = (covered.clone(), open.clone(), noted.clone());
    let cover = || panel().width(px(100.0)).height(px(50.0)).shrink(0.0);
    let above = panel()
        .absolute()
        .inset(Edges {
            left: px(0.0),
            top: px(0.0),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .child(show(move || covers.get(), move || cover().disabled(true)))
        .child(show(
            move || notes.get(),
            move || panel().width(px(0.0)).child(cover()).exit(Spring::SMOOTH),
        ));
    let slot = Element::new(Slot(7)).width(px(100.0)).height(px(100.0));
    let mut harness = harness(panel().child(slot).child(above).overlay(
        opens,
        Placement::Cover,
        || {
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .exit(Spring::SMOOTH)
        },
    ));
    let under = |harness: &mut Harness| {
        [25.0, 75.0].map(|y| {
            let app = harness.app();
            app.widget_under(at(50.0, y), PointerKind::Touch, |slot: &Slot| slot.0)
                .is_some()
        })
    };
    harness.frame();
    assert_eq!(under(&mut harness), [true, true]);
    for (cover, seen, what) in [
        (&covered, [false, true], "disabled"),
        (&noted, [false, true], "a note"),
        (&open, [false, false], "a dialog"),
    ] {
        cover.set(true);
        harness.frame();
        assert_eq!(under(&mut harness), seen, "{what}");
        cover.set(false);
        harness.frame();
        if harness.app().is_animating() {
            harness.advance(Duration::from_millis(16));
            assert_eq!(under(&mut harness), seen, "{what} that fades");
        }
        while harness.app().is_animating() {
            harness.advance(Duration::from_millis(16));
        }
        assert_eq!(under(&mut harness), [true, true]);
    }
}
