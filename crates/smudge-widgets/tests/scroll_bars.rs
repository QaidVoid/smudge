//! When the scrollbars of a view show, for a mouse and for a finger.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, IntoElement, show};
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{Handled, InputEvent, Pointer, PointerButton, PointerId};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::WindowAttributes;
use smudge_test::{FrameReport, Harness};
use smudge_widgets::{ScrollAxis, ScrollExt, column, scroll, virtual_list};

const STEP: Duration = Duration::from_millis(16);

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Opens a window of 120 by 100 pixels in one color around `view`.
fn window<E: IntoElement>(view: impl Fn() -> E + 'static) -> Harness {
    let mut harness = Harness::new(120.0, 100.0, 1.0, move || panel().column().child(view()));
    harness.settle();
    harness
}

fn tall() -> Harness {
    window(|| scroll(panel().height(px(400.0))).height(px(100.0)))
}

/// Whether anything shows in the strip of the vertical scrollbar.
fn vertical(harness: &Harness) -> bool {
    (0..100).any(|y| harness.pixel(116, y) != harness.pixel(100, 50))
}

/// Whether anything shows in the strip of the horizontal scrollbar.
fn horizontal(harness: &Harness) -> bool {
    (0..110).any(|x| harness.pixel(x, 96) != harness.pixel(100, 50))
}

/// Moves a finger that scrolls, and rests it before it lifts, so nothing is
/// flung.
fn swipe(harness: &mut Harness, from: Point, to: Point) {
    harness.touch_down(1, from);
    harness.touch_move(1, to);
    harness.advance(Duration::from_millis(200));
    harness.touch_up(1, to);
    harness.settle();
}

/// Lets the time pass until the scrollbars begin to go, and returns the
/// frames of their fade.
fn fade(harness: &mut Harness) -> Vec<FrameReport> {
    let due = harness.app().next_deadline().expect("the scrollbars wait");
    let mut frames = vec![harness.advance(Duration::from_millis(800))];
    assert!(harness.app().next_deadline().is_none_or(|next| next > due));
    while harness.app().is_animating() {
        frames.push(harness.advance(STEP));
        assert!(frames.len() < 100, "the fade ends");
    }
    frames
}

#[test]
fn a_finger_shows_the_scrollbar_until_it_rested() {
    let mut harness = tall();
    assert!(vertical(&harness), "no pointer has come yet");
    harness.touch_down(1, at(50.0, 50.0));
    harness.touch_up(1, at(50.0, 50.0));
    harness.settle();
    fade_without_wait(&mut harness);
    assert!(!vertical(&harness), "a tap scrolls nothing");

    swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
    assert!(vertical(&harness));
    harness.advance(Duration::from_millis(500));
    harness.settle();
    assert!(vertical(&harness), "the finger moved a moment ago");
    swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
    harness.advance(Duration::from_millis(500));
    harness.settle();
    assert!(vertical(&harness), "it moved again meanwhile");

    fade(&mut harness);
    assert!(!vertical(&harness));
    assert!(harness.app().next_deadline().is_none(), "nothing waits");
    assert!(!harness.app().is_animating());
    harness.assert_matches_full_repaint();
}

fn fade_without_wait(harness: &mut Harness) {
    for _ in 0..100 {
        harness.advance(STEP);
    }
    harness.settle();
}

#[test]
fn a_fade_repaints_only_the_strip_of_the_scrollbar() {
    let mut harness = tall();
    swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
    let frames = fade(&mut harness);
    assert!(frames.len() > 5, "it fades over {} frames", frames.len());
    for frame in frames {
        assert!(!frame.layout_ran && !frame.full);
        let strip = frame.damage.iter().all(|rect| rect.x >= 112);
        assert!(strip, "it repainted {:?}", frame.damage);
    }
}

#[test]
fn reduced_motion_takes_the_scrollbar_away_at_once() {
    let mut harness = tall();
    harness.app().set_reduced_motion(true);
    swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
    assert!(vertical(&harness));
    harness.advance(Duration::from_millis(800));
    harness.settle();
    assert!(!vertical(&harness));
    assert!(!harness.app().is_animating());
}

#[test]
fn a_mouse_brings_the_scrollbar_back_for_good() {
    let mut touchpad = Pointer::touch(PointerId(1));
    touchpad.on_touchpad = true;
    let mouse = [
        InputEvent::PointerMotion {
            delta: at(1.0, 0.0),
        },
        InputEvent::PointerDown {
            position: at(50.0, 50.0),
            button: PointerButton::Primary,
            pointer: touchpad,
        },
        InputEvent::pointer_moved(at(50.0, 50.0)),
        InputEvent::Wheel {
            delta: at(0.0, 10.0),
        },
        InputEvent::PointerMoved {
            position: at(50.0, 50.0),
            pointer: Pointer::pen(PointerId(2)),
        },
    ];
    for event in mouse {
        let mut harness = tall();
        harness.app().point_by_finger();
        fade_without_wait(&mut harness);
        assert!(!vertical(&harness));
        harness.event(event.clone());
        harness.frame();
        harness.settle();
        assert!(vertical(&harness), "{event:?}");
        fade_without_wait(&mut harness);
        assert!(vertical(&harness), "{event:?}");
    }
}

#[test]
fn a_finger_keeps_its_tap_in_the_strip_while_a_mouse_moves() {
    for long in [false, true] {
        let presses = Rc::new(Cell::new(0));
        let pressed = Rc::clone(&presses);
        let mut harness = window(move || {
            let (tapped, held) = (Rc::clone(&pressed), Rc::clone(&pressed));
            let row = panel()
                .height(px(400.0))
                .on_press(move || tapped.set(tapped.get() + 1))
                .on_context_menu(move |_| held.set(held.get() + 10));
            scroll(row).height(px(100.0))
        });
        harness.touch_down(1, at(116.0, 60.0));
        harness.advance(STEP);
        harness.event(InputEvent::pointer_moved(at(30.0, 30.0)));
        harness.advance(if long { Duration::from_secs(1) } else { STEP });
        harness.touch_up(1, at(116.0, 60.0));
        harness.settle();
        assert_eq!(presses.get(), if long { 10 } else { 1 });
    }
}

#[test]
fn a_mouse_presses_the_scrollbar_after_a_finger_without_a_move() {
    let offset = RwSignal::new(0.0);
    let scrolled = offset.clone();
    let mut harness = window(move || {
        let row = panel().height(px(400.0));
        scroll(row).offset(scrolled.clone()).height(px(100.0))
    });
    harness.touch_down(1, at(50.0, 50.0));
    harness.touch_up(1, at(50.0, 50.0));
    fade_without_wait(&mut harness);
    harness.event(InputEvent::PointerDown {
        position: at(116.0, 90.0),
        button: PointerButton::Primary,
        pointer: Pointer::MOUSE,
    });
    harness.settle();
    assert_eq!(offset.get(), 100.0, "the mouse pages");
}

#[test]
fn a_finger_after_a_mouse_lets_the_scrollbar_wait() {
    let mut harness = tall();
    harness.move_to(at(50.0, 50.0));
    harness.settle();
    let shown = harness.pixel(116, 1);
    harness.touch_down(1, at(50.0, 80.0));
    for step in 0..12_u8 {
        harness.advance(STEP);
        assert_eq!(harness.pixel(116, 1), shown, "after {step} frames");
    }
    harness.touch_move(1, at(50.0, 78.0));
    harness.advance(STEP);
    assert_eq!(harness.pixel(116, 1), shown);
    harness.advance(Duration::from_millis(600));
    fade_without_wait(&mut harness);
    assert!(!vertical(&harness), "it scrolled nothing");
}

#[test]
fn a_finger_that_moves_nothing_shows_no_scrollbar() {
    let mut harness = tall();
    harness.app().point_by_finger();
    fade_without_wait(&mut harness);
    swipe(&mut harness, at(50.0, 50.0), at(50.0, 80.0));
    assert!(!vertical(&harness), "the view is at its top");
    assert!(harness.app().next_deadline().is_none());
    swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
    assert!(vertical(&harness));
}

#[test]
fn a_stylesheet_that_fades_the_scrollbar_keeps_it_away_for_a_finger() {
    let sheets = [
        ("scrollbar { opacity: 0.6; }", false),
        (
            "scrollbar.vertical { opacity: 1; transition: none; }",
            false,
        ),
        ("scrollbar.idle { background-color: #ff0000; }", false),
        ("scrollbar.idle { opacity: 1 !important; }", true),
    ];
    for (css, stays) in sheets {
        let mut harness = tall();
        let sheet = Stylesheet::parse("app.css", css);
        assert!(sheet.diagnostics().is_empty(), "{css}");
        harness.app().add_stylesheet(sheet);
        harness.settle();
        let mouse = harness.pixel(116, 1);
        harness.touch_down(1, at(50.0, 50.0));
        harness.touch_up(1, at(50.0, 50.0));
        harness.settle();
        assert_eq!(harness.pixel(116, 1), mouse, "{css}");
        fade_without_wait(&mut harness);
        assert_eq!(vertical(&harness), stays, "{css}");
        harness.move_to(at(50.0, 50.0));
        fade_without_wait(&mut harness);
        assert_eq!(harness.pixel(116, 1), mouse, "{css}");
    }
}

#[test]
fn a_finger_that_scrolls_at_the_edge_keeps_the_scrollbar() {
    let mut harness = window(|| {
        let row = panel().height(px(4000.0)).on_long_press(|_| {});
        scroll(row.on_drag(|_| Handled::No).keep_pointer_drag()).height(px(100.0))
    });
    harness.app().point_by_finger();
    fade_without_wait(&mut harness);
    harness.touch_down(1, at(50.0, 50.0));
    harness.advance(Duration::from_millis(600));
    harness.touch_move(1, at(50.0, 97.0));
    for frame in 0..100 {
        harness.advance(STEP);
        assert!(frame < 5 || vertical(&harness), "after {frame} frames");
    }
}

#[test]
fn a_window_that_opens_under_a_finger_has_no_scrollbar() {
    let mut harness = tall();
    harness.app().point_by_finger();
    let id = harness.app().open_surface(
        WindowAttributes::new().size(Size::new(120.0, 100.0)),
        || {
            panel()
                .column()
                .child(scroll(panel().height(px(400.0))).height(px(100.0)))
        },
    );
    harness.frame();
    let mut second = harness.surface(id.id());
    second.frame();
    second.frame();
    let background = second.pixel(100, 50);
    assert!((0..100).all(|y| second.pixel(116, y) == background));
}

#[test]
fn a_rebuilt_view_starts_without_its_scrollbar() {
    let build = || {
        panel()
            .column()
            .child(scroll(panel().height(px(400.0))).height(px(100.0)))
    };
    let mut harness = Harness::new(120.0, 100.0, 1.0, build);
    harness.settle();
    swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
    assert!(vertical(&harness));
    harness.app().remount(build);
    harness.settle();
    fade_without_wait(&mut harness);
    assert!(!vertical(&harness));
    assert!(harness.app().next_deadline().is_none());
}

#[test]
fn a_finger_goes_through_the_strip_and_a_mouse_does_not() {
    let presses = Rc::new(Cell::new(0));
    let offset = RwSignal::new(0.0);
    let (pressed, scrolled) = (Rc::clone(&presses), offset.clone());
    let mut harness = window(move || {
        let pressed = Rc::clone(&pressed);
        let row = panel()
            .height(px(400.0))
            .on_press(move || pressed.set(pressed.get() + 1));
        scroll(row).offset(scrolled.clone()).height(px(100.0))
    });
    for shown in [false, true] {
        if shown {
            swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
        }
        let before = (presses.get(), offset.get());
        harness.touch_down(1, at(116.0, 90.0));
        harness.touch_up(1, at(116.0, 90.0));
        harness.settle();
        assert_eq!((presses.get(), offset.get()), (before.0 + 1, before.1));
    }
    let presses_before = presses.get();
    harness.click(at(116.0, 90.0));
    assert_eq!(presses.get(), presses_before);
    assert!(offset.get() > 100.0, "the mouse pages");
}

#[test]
fn a_finger_from_another_view_shows_the_scrollbar_too() {
    let mut harness = tall();
    harness.event(InputEvent::PointerHandedOver {
        position: at(50.0, 80.0),
        pointer: Pointer::touch(PointerId(1)),
    });
    fade_without_wait(&mut harness);
    assert!(!vertical(&harness), "it did not scroll yet");
    harness.touch_move(1, at(50.0, 40.0));
    harness.settle();
    assert!(vertical(&harness));
}

#[test]
fn a_finger_shows_only_the_scrollbar_of_the_view_it_scrolls() {
    let mut harness = window(|| {
        let strip = scroll(panel().width(px(500.0)).height(px(100.0)))
            .axis(ScrollAxis::Horizontal)
            .height(px(100.0))
            .shrink(0.0);
        scroll(column().child(strip).child(panel().height(px(300.0)))).height(px(100.0))
    });
    harness.app().point_by_finger();
    fade_without_wait(&mut harness);
    swipe(&mut harness, at(80.0, 50.0), at(40.0, 50.0));
    assert!(horizontal(&harness) && !vertical(&harness));
    fade(&mut harness);
    assert!(!horizontal(&harness));
    swipe(&mut harness, at(50.0, 60.0), at(50.0, 50.0));
    assert!(vertical(&harness));
}

#[test]
fn a_list_shows_its_scrollbar_for_a_finger() {
    let row = |_| -> Element<Panel> { panel().height(px(20.0)) };
    let mut harness = window(move || virtual_list(|| 1000, 20.0, row).height(px(100.0)));
    harness.app().point_by_finger();
    fade_without_wait(&mut harness);
    assert!(!vertical(&harness));
    swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
    assert!(vertical(&harness));
    fade(&mut harness);
    assert!(!vertical(&harness));
}

#[test]
fn a_fling_keeps_the_scrollbar_until_it_ends() {
    let mut harness = window(|| scroll(panel().height(px(40_000.0))).height(px(100.0)));
    harness.touch_down(1, at(50.0, 95.0));
    for step in 1..=8_u8 {
        harness.advance(Duration::from_millis(4));
        harness.touch_move(1, at(50.0, 95.0 - f32::from(step) * 10.0));
    }
    harness.touch_up(1, at(50.0, 15.0));
    let mut flung = Duration::ZERO;
    while harness.app().is_animating() {
        assert!(vertical(&harness), "after {flung:?}");
        harness.advance(STEP);
        flung += STEP;
    }
    assert!(flung > Duration::from_millis(850), "it took {flung:?}");
    fade(&mut harness);
    assert!(!vertical(&harness));
}

#[test]
fn content_that_changes_during_the_fade_leaves_nothing_behind() {
    for heights in [[90.0, 90.0], [90.0, 400.0], [4000.0, 200.0]] {
        let height = RwSignal::new(px(400.0));
        let set = height.clone();
        let mut harness = window(move || {
            let height = height.clone();
            scroll(panel().height(move || height.get()).shrink(0.0)).height(px(100.0))
        });
        swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
        harness.advance(Duration::from_millis(800));
        for height in heights {
            harness.advance(STEP);
            harness.advance(STEP);
            set.set(px(height));
            harness.advance(STEP);
            harness.assert_matches_full_repaint();
        }
        fade_without_wait(&mut harness);
        assert!(!vertical(&harness), "{heights:?}");
        assert!(harness.app().next_deadline().is_none());
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_view_that_goes_takes_its_wait_with_it() {
    for wait in [0, 850] {
        let shown = RwSignal::new(true);
        let shows = shown.clone();
        let mut harness = window(move || {
            let shows = shows.clone();
            let view = || scroll(panel().height(px(400.0)).background(Color::BLACK));
            show(move || shows.get(), move || view().height(px(100.0)))
        });
        swipe(&mut harness, at(50.0, 80.0), at(50.0, 50.0));
        harness.advance(Duration::from_millis(wait));
        shown.set(false);
        harness.settle();
        assert!(harness.app().next_deadline().is_none(), "nothing waits");
        assert!(!harness.app().is_animating());
        harness.assert_matches_full_repaint();
    }
}
