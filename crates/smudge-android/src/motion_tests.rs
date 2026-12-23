use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Handled, InputEvent, Pointer, PointerButton, PointerKind};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Direction, px};
use smudge_core::widget::panel;
use smudge_platform::WindowOptions;

use super::{Motion, Pointers, newest};
use crate::host::Host;
use crate::{run, wire};

const FINGER: i32 = 1;
const PEN: i32 = 2;
const MOUSE: i32 = 3;
const ERASER: i32 = 4;

/// A phone with two pixels per logical pixel, whose clock starts at zero.
struct Phone {
    pointers: Pointers,
    start: Instant,
}

impl Phone {
    fn new() -> Phone {
        Phone {
            pointers: Pointers::default(),
            start: Instant::now(),
        }
    }

    /// Reports pointers of `who` that are at `places` in each sample, whose
    /// time in milliseconds comes first.
    fn motion(
        &mut self,
        (action, which): (i32, i32),
        buttons: i32,
        who: &[[i32; 2]],
        samples: &[(i64, &[(f32, f32)])],
    ) -> Vec<InputEvent> {
        let times: Vec<_> = samples.iter().map(|(time, _)| time * 1_000_000).collect();
        let axes: Vec<_> = samples
            .iter()
            .flat_map(|(_, places)| places.iter())
            .flat_map(|(x, y)| [*x, *y, 0.5, 0.0, 0.0])
            .collect();
        let start = self.start;
        self.pointers.read(
            Motion {
                action,
                which,
                buttons,
                who: who.as_flattened(),
                times: &times,
                axes: &axes,
            },
            2.0,
            |time| start + Duration::from_nanos(time as u64),
            Vec::new(),
        )
    }

    fn at(&self, pointer: &Pointer) -> u128 {
        let time = pointer.time.expect("the sample has a time");
        (time - self.start).as_millis()
    }
}

/// The kind of an event, its place and its button.
fn told(event: &InputEvent) -> (&'static str, Option<(f32, f32)>, Option<PointerButton>) {
    let place = |point: &Point| Some((point.x, point.y));
    match event {
        InputEvent::PointerMoved { position, .. } => ("move", place(position), None),
        InputEvent::PointerDown {
            position, button, ..
        } => ("down", place(position), Some(*button)),
        InputEvent::PointerUp {
            position, button, ..
        } => ("up", place(position), Some(*button)),
        InputEvent::PointerCancelled { .. } => ("cancel", None, None),
        InputEvent::PointerLeft { .. } => ("left", None, None),
        InputEvent::PointerHandedOver { position, .. } => ("handed", place(position), None),
        _ => panic!("no other event comes from a pointer"),
    }
}

fn pointer(event: &InputEvent) -> Pointer {
    match event {
        InputEvent::PointerMoved { pointer, .. }
        | InputEvent::PointerDown { pointer, .. }
        | InputEvent::PointerUp { pointer, .. }
        | InputEvent::PointerCancelled { pointer }
        | InputEvent::PointerLeft { pointer }
        | InputEvent::PointerHandedOver { pointer, .. } => *pointer,
        _ => panic!("no other event comes from a pointer"),
    }
}

#[test]
fn a_move_brings_the_samples_before_it_with_their_own_times() {
    let mut phone = Phone::new();
    let finger = &[[0, FINGER]];
    phone.motion((wire::DOWN, 0), 0, finger, &[(0, &[(20.0, 40.0)])]);
    let moved = phone.motion(
        (wire::MOVED, -1),
        0,
        finger,
        &[
            (4, &[(20.0, 50.0)]),
            (8, &[(20.0, 60.0)]),
            (12, &[(20.0, 80.0)]),
        ],
    );
    let places: Vec<_> = moved.iter().map(|event| told(event).1).collect();
    assert_eq!(
        places,
        [Some((10.0, 25.0)), Some((10.0, 30.0)), Some((10.0, 40.0))]
    );
    let times: Vec<_> = moved
        .iter()
        .map(|event| phone.at(&pointer(event)))
        .collect();
    assert_eq!(times, [4, 8, 12]);
}

#[test]
fn each_finger_keeps_its_number_when_another_one_is_lifted() {
    let mut phone = Phone::new();
    let one = phone.motion((wire::DOWN, 0), 0, &[[0, FINGER]], &[(0, &[(2.0, 2.0)])]);
    let both = &[[0, FINGER], [1, FINGER]];
    let places: &[(f32, f32)] = &[(2.0, 2.0), (40.0, 2.0)];
    let two = phone.motion((wire::DOWN, 1), 0, both, &[(5, places)]);
    let (first, second) = (pointer(&one[0]).id, pointer(&two[0]).id);
    assert_eq!(two.len(), 1, "only the new finger comes down");
    assert_ne!(first, second);
    assert_ne!(first, Pointer::MOUSE.id);

    let up = phone.motion((wire::UP, 0), 0, both, &[(9, places)]);
    assert_eq!(up.len(), 1);
    assert_eq!(pointer(&up[0]).id, first);
    let moved = phone.motion(
        (wire::MOVED, -1),
        0,
        &[[1, FINGER]],
        &[(12, &[(44.0, 2.0)])],
    );
    assert_eq!(pointer(&moved[0]).id, second);
}

#[test]
fn the_other_fingers_move_before_one_comes_down_or_goes_up() {
    let mut phone = Phone::new();
    let first = &[[0, FINGER]];
    let both = &[[0, FINGER], [1, FINGER]];
    phone.motion((wire::DOWN, 0), 0, first, &[(0, &[(20.0, 2.0)])]);
    let moved = Some((20.0, 1.0));
    let down = phone.motion(
        (wire::DOWN, 1),
        0,
        both,
        &[(5, &[(40.0, 2.0), (80.0, 2.0)])],
    );
    let kinds: Vec<_> = down.iter().map(told).collect();
    let primary = Some(PointerButton::Primary);
    assert_eq!(
        kinds,
        [("move", moved, None), ("down", Some((40.0, 1.0)), primary),]
    );
    assert_ne!(pointer(&down[0]).id, pointer(&down[1]).id);
    let up = phone.motion((wire::UP, 0), 0, both, &[(9, &[(40.0, 2.0), (90.0, 2.0)])]);
    let kinds: Vec<_> = up.iter().map(told).collect();
    assert_eq!(
        kinds,
        [("move", Some((45.0, 1.0)), None), ("up", moved, primary)]
    );
}

#[test]
fn a_cancel_takes_every_finger_or_only_the_one_it_names() {
    let mut phone = Phone::new();
    let both = &[[0, FINGER], [1, FINGER]];
    let places: &[(f32, f32)] = &[(2.0, 2.0), (40.0, 2.0)];
    phone.motion((wire::DOWN, 0), 0, &both[..1], &[(0, &places[..1])]);
    phone.motion((wire::DOWN, 1), 0, both, &[(0, places)]);
    let palm = phone.motion((wire::CANCEL, 1), 0, both, &[(0, places)]);
    assert_eq!(palm.len(), 1);
    assert_eq!(told(&palm[0]).0, "cancel");
    phone.motion((wire::DOWN, 1), 0, both, &[(0, places)]);

    let dummy = &[[0, 0]];
    let all = phone.motion((wire::CANCEL, -1), 0, dummy, &[(0, &[(0.0, 0.0)])]);
    let kinds: Vec<_> = all.iter().map(|event| told(event).0).collect();
    assert_eq!(kinds, ["cancel", "cancel"], "also those it does not name");
    assert_eq!(pointer(&all[1]).id, pointer(&palm[0]).id);
    let again = phone.motion((wire::CANCEL, -1), 0, dummy, &[(0, &[(0.0, 0.0)])]);
    assert_eq!(again, [], "none is left");
}

#[test]
fn a_mouse_reports_each_button_once() {
    let mut phone = Phone::new();
    let mouse = &[[0, MOUSE]];
    let mut act = |action, which, buttons| -> Vec<_> {
        phone
            .motion((action, which), buttons, mouse, &[(0, &[(2.0, 4.0)])])
            .iter()
            .map(|event| {
                assert_eq!(pointer(event).kind, PointerKind::Mouse);
                assert_eq!(pointer(event).id, Pointer::MOUSE.id);
                let (kind, _, button) = told(event);
                (kind, button)
            })
            .collect()
    };
    let (main, menu) = (Some(PointerButton::Primary), Some(PointerButton::Secondary));
    assert_eq!(act(wire::HOVER, -1, 0), [("move", None)]);
    assert_eq!(act(wire::LEAVE, -1, 1), [], "a press ends the hover");
    assert_eq!(act(wire::DOWN, 0, 1), [("down", main)]);
    assert_eq!(act(wire::MOVED, -1, 1), [("move", None)]);
    assert_eq!(act(wire::MOVED, -1, 3), [("move", None), ("down", menu)]);
    assert_eq!(act(wire::MOVED, -1, 2), [("move", None), ("up", main)]);
    assert_eq!(act(wire::UP, 0, 0), [("up", menu)]);
    assert_eq!(act(wire::LEAVE, -1, 0), [("left", None)]);
    assert_eq!(
        act(wire::DOWN, 0, 0),
        [("down", main)],
        "no button is named"
    );
    assert_eq!(act(wire::UP, 0, 0), [("up", main)]);
    assert_eq!(act(wire::DOWN, 0, 1), [("down", main)]);
    assert_eq!(act(wire::CANCEL, -1, 0), [("cancel", None)]);
    assert_eq!(act(wire::UP, 0, 0), [], "the cancel ended the press");
}

#[test]
fn a_pen_tells_its_end_its_pressure_and_its_tilt() {
    let mut pointers = Pointers::default();
    let now = Instant::now();
    let mut lean = |tool, tilt: f32, points: f32| {
        let told = pointers.read(
            Motion {
                action: wire::DOWN,
                which: 0,
                buttons: 0,
                who: &[0, tool],
                times: &[0],
                axes: &[2.0, 2.0, 1.5, tilt.to_radians(), points.to_radians()],
            },
            2.0,
            |_| now,
            Vec::new(),
        );
        pointer(&told[0])
    };
    let near = |pointer: &Pointer, x: f32, y: f32| {
        let tilt = pointer.tilt.expect("a pen tells its tilt");
        assert!((tilt.0 - x).abs() < 0.01 && (tilt.1 - y).abs() < 0.01);
    };
    let pen = lean(PEN, 30.0, 0.0);
    assert_eq!(pen.kind, PointerKind::Pen);
    assert_eq!(pen.pressure, Some(1.0), "the pressure ends at one");
    near(&pen, 0.0, 30.0);
    near(&lean(PEN, 30.0, 90.0), -30.0, 0.0);
    near(&lean(PEN, 30.0, 180.0), 0.0, -30.0);
    let eraser = lean(ERASER, 0.0, 0.0);
    assert_eq!(eraser.kind, PointerKind::Eraser);
    assert_ne!(eraser.id, pen.id);
}

/// The kinds of the events with their buttons.
fn kinds(events: &[InputEvent]) -> Vec<(&'static str, Option<PointerButton>)> {
    let kind = |event| (told(event).0, told(event).2);
    events.iter().map(kind).collect()
}

const MAIN: Option<PointerButton> = Some(PointerButton::Primary);
const SIDE: Option<PointerButton> = Some(PointerButton::Secondary);

#[test]
fn a_pen_that_is_turned_over_ends_its_stroke_and_begins_another() {
    let turns = [
        (PEN, ERASER, PointerKind::Pen, PointerKind::Eraser),
        (ERASER, PEN, PointerKind::Eraser, PointerKind::Pen),
    ];
    for (from, to, first, second) in turns {
        let ends = [
            (wire::MOVED, -1, None),
            (wire::UP, 0, Some(("up", MAIN))),
            (wire::CANCEL, 0, Some(("cancel", None))),
        ];
        for (action, which, then) in ends {
            let mut phone = Phone::new();
            phone.motion((wire::DOWN, 0), 0, &[[3, from]], &[(0, &[(2.0, 4.0)])]);
            let turned = phone.motion((action, which), 0, &[[3, to]], &[(8, &[(6.0, 8.0)])]);
            let mut expected = vec![("cancel", None), ("down", MAIN)];
            expected.extend(then);
            assert_eq!(kinds(&turned), expected);
            assert_eq!(pointer(&turned[0]).kind, first);
            assert_eq!(phone.at(&pointer(&turned[0])), 8);
            assert_eq!(told(&turned[1]).1, Some((3.0, 4.0)));
            for event in &turned[1..] {
                assert_eq!(pointer(event).kind, second);
                assert_eq!(pointer(event).id, pointer(&turned[1]).id);
            }
            if action == wire::MOVED {
                let on = phone.motion((action, -1), 0, &[[3, to]], &[(9, &[(8.0, 8.0)])]);
                assert_eq!(kinds(&on), [("move", None)], "it turned once");
            }
        }
    }
}

#[test]
fn a_pen_that_is_turned_over_leaves_a_finger_and_another_pen_alone() {
    let mut phone = Phone::new();
    let places: &[(f32, f32)] = &[(2.0, 2.0), (8.0, 8.0)];
    phone.motion((wire::DOWN, 0), 0, &[[1, FINGER]], &[(0, &places[..1])]);
    phone.motion((wire::DOWN, 0), 0, &[[0, PEN]], &[(1, &places[..1])]);
    let pens = &[[0, PEN], [1, PEN]];
    let down = phone.motion((wire::DOWN, 1), 0, pens, &[(2, places)]);
    let second = pointer(&down[0]);
    let turned = &[[0, PEN], [1, ERASER]];
    let told_of = phone.motion((wire::MOVED, -1), 0, turned, &[(3, places)]);
    let ended: Vec<_> = told_of
        .iter()
        .filter(|event| told(event).0 == "cancel")
        .map(|event| pointer(event).id)
        .collect();
    assert_eq!(ended, [second.id]);
}

#[test]
fn a_pen_that_is_turned_over_with_its_side_button_held_presses_it_again() {
    for finger in [false, true] {
        let mut phone = Phone::new();
        let who = |tool| [[1, FINGER], [0, tool]];
        let from = usize::from(!finger);
        let places: &[(f32, f32)] = &[(8.0, 8.0), (2.0, 4.0)];
        phone.motion((wire::DOWN, 0), 0, &who(PEN)[..1], &[(0, &places[..1])]);
        let which = i32::from(finger);
        let down = (wire::DOWN, which);
        phone.motion(down, 32, &who(PEN)[from..], &[(0, &places[from..])]);
        for time in 1..3 {
            let who = &who(ERASER)[from..];
            let mut told_of = phone.motion((wire::MOVED, -1), 32, who, &[(time, &places[from..])]);
            told_of.retain(|event| pointer(event).kind != PointerKind::Touch);
            let expected: &[_] = match time {
                1 => &[("cancel", None), ("down", MAIN), ("down", SIDE)],
                _ => &[("move", None)],
            };
            assert_eq!(kinds(&told_of), expected);
            assert!(time > 1 || pointer(&told_of[2]).kind == PointerKind::Eraser);
        }
    }
}

#[test]
fn a_pen_that_is_turned_over_is_told_with_the_first_place_that_makes_sense() {
    let mut phone = Phone::new();
    phone.motion((wire::DOWN, 0), 0, &[[0, PEN]], &[(0, &[(2.0, 2.0)])]);
    let samples: &[(i64, &[(f32, f32)])] = &[
        (1, &[(f32::INFINITY, 2.0)]),
        (2, &[(4.0, 2.0)]),
        (3, &[(6.0, 2.0)]),
    ];
    let told_of = phone.motion((wire::MOVED, -1), 0, &[[0, ERASER]], samples);
    assert_eq!(
        kinds(&told_of),
        [("cancel", None), ("down", MAIN), ("move", None)]
    );
    assert_eq!(told(&told_of[1]).1, Some((2.0, 1.0)));
    assert_eq!(phone.at(&pointer(&told_of[1])), 2);
}

#[test]
fn a_pen_that_is_turned_over_while_another_pointer_goes_down_turns_first() {
    let mut phone = Phone::new();
    let places: &[(f32, f32)] = &[(2.0, 2.0), (8.0, 8.0)];
    phone.motion((wire::DOWN, 0), 0, &[[0, PEN]], &[(0, &places[..1])]);
    let who = &[[0, ERASER], [1, FINGER]];
    let told_of = phone.motion((wire::DOWN, 1), 0, who, &[(1, places)]);
    assert_eq!(
        kinds(&told_of),
        [("cancel", None), ("down", MAIN), ("down", MAIN)]
    );
    assert_eq!(pointer(&told_of[1]).kind, PointerKind::Eraser);
    assert_eq!(pointer(&told_of[2]).kind, PointerKind::Touch);
}

#[test]
fn a_cancel_of_everything_ends_the_stroke_of_a_pen_that_was_turned_over() {
    let mut phone = Phone::new();
    let place: &[(i64, &[(f32, f32)])] = &[(0, &[(2.0, 2.0)])];
    phone.motion((wire::DOWN, 0), 0, &[[0, PEN]], place);
    let told_of = phone.motion((wire::CANCEL, -1), 0, &[[0, ERASER]], place);
    assert_eq!(kinds(&told_of), [("cancel", None)]);
    assert_eq!(pointer(&told_of[0]).kind, PointerKind::Pen);
    let none = phone.motion((wire::CANCEL, -1), 0, &[[0, ERASER]], place);
    assert_eq!(kinds(&none), []);
}

#[test]
fn a_pen_that_leaves_with_its_side_button_held_lets_go_of_it() {
    let mut phone = Phone::new();
    let pen = &[[0, PEN]];
    let mut act = |action, buttons| -> Vec<_> {
        phone
            .motion((action, -1), buttons, pen, &[(0, &[(2.0, 4.0)])])
            .iter()
            .map(|event| (told(event).0, told(event).2))
            .collect()
    };
    let side = Some(PointerButton::Secondary);
    assert_eq!(act(wire::HOVER, 32), [("move", None), ("down", side)]);
    assert_eq!(act(wire::LEAVE, 32), [("cancel", None), ("left", None)]);
    assert_eq!(act(wire::HOVER, 0), [("move", None)], "it comes back free");
    assert_eq!(act(wire::LEAVE, 0), [("left", None)]);
}

#[test]
fn a_finger_that_hovers_is_not_told() {
    let mut phone = Phone::new();
    let finger = &[[0, FINGER]];
    for action in [wire::HOVER, wire::LEAVE] {
        assert_eq!(
            phone.motion((action, -1), 0, finger, &[(0, &[(2.0, 2.0)])]),
            []
        );
    }
}

#[test]
fn a_swipe_on_a_touchpad_keeps_its_fingers_apart_from_those_on_the_screen() {
    let mut phone = Phone::new();
    for (tool, on_touchpad) in [(FINGER, false), (wire::TOUCHPAD, true)] {
        let down = phone.motion((wire::DOWN, 0), 0, &[[0, tool]], &[(0, &[(2.0, 2.0)])]);
        let finger = pointer(&down[0]);
        assert_eq!(finger.kind, PointerKind::Touch);
        assert_eq!(finger.on_touchpad, on_touchpad);
    }
}

#[test]
fn a_finger_from_another_view_enters_where_it_went_down() {
    let mut phone = Phone::new();
    let told_of = phone.motion(
        (wire::HANDED, 0),
        0,
        &[[0, FINGER]],
        &[
            (0, &[(20.0, 100.0)]),
            (8, &[(20.0, 90.0)]),
            (16, &[(20.0, 70.0)]),
        ],
    );
    let kinds: Vec<_> = told_of.iter().map(|event| told(event).0).collect();
    assert_eq!(kinds, ["handed", "move", "move"]);
    assert_eq!(told(&told_of[0]).1, Some((10.0, 50.0)));
    assert_eq!(phone.at(&pointer(&told_of[2])), 16);
}

#[test]
fn a_long_history_keeps_its_newest_samples() {
    assert_eq!(newest(3), (0, 3));
    assert_eq!(newest(4096), (0, 4096));
    assert_eq!(newest(5000), (904, 4096));
    assert_eq!(newest(-1), (0, 0));
}

#[test]
fn a_call_that_makes_no_sense_is_not_told() {
    let mut phone = Phone::new();
    let finger = &[[0, FINGER]];
    let odd = [
        phone.motion((wire::DOWN, 3), 0, finger, &[(0, &[(2.0, 2.0)])]),
        phone.motion((wire::DOWN, 0), 0, finger, &[]),
        phone.motion((wire::DOWN, 0), 0, finger, &[(0, &[])]),
        phone.motion((wire::DOWN, 0), 0, finger, &[(0, &[(f32::NAN, 2.0)])]),
        phone.motion((99, 0), 0, finger, &[(0, &[(2.0, 2.0)])]),
    ];
    assert!(odd.iter().all(Vec::is_empty));
}

/// A wheel that turns at a place, by a way to the right and down.
fn wheel(axes: &[f32; wire::AXES]) -> Motion<'_> {
    Motion {
        action: wire::WHEEL,
        which: 0,
        buttons: 0,
        who: &[0, MOUSE],
        times: &[0],
        axes,
    }
}

#[test]
fn a_wheel_tells_where_the_mouse_is_and_then_scrolls_by_any_fraction() {
    let now = Instant::now();
    let read = |right, down| {
        let axes = [40.0, 60.0, right, down, 0.0];
        Pointers::default().read(wheel(&axes), 2.0, |_| now, Vec::new())
    };
    let told_of = read(-3.0, 0.5);
    assert_eq!(told(&told_of[0]), ("move", Some((20.0, 30.0)), None));
    assert_eq!(pointer(&told_of[0]).id, Pointer::MOUSE.id);
    let delta = Point { x: -1.5, y: 0.25 };
    assert_eq!(told_of[1..], [InputEvent::Wheel { delta }]);
    assert_eq!(read(f32::NAN, 1.0), []);
    assert_eq!(read(1.0, f32::INFINITY), []);
    assert_eq!(read(0.0, 0.0), [], "nothing turned");
}

/// Where the wheel was heard, and how far it scrolls to the right and down.
type Turns = Rc<RefCell<Vec<(&'static str, f32, f32)>>>;

/// Two halves side by side, each 50 logical pixels wide, that hear the wheel.
fn halves() -> (Host, Turns) {
    let turned = Turns::default();
    let log = Rc::clone(&turned);
    let main = move || {
        let log = Rc::clone(&log);
        let view = move || {
            let half = |name: &'static str| {
                let log = Rc::clone(&log);
                panel()
                    .width(px(50.0))
                    .height(px(100.0))
                    .on_wheel(move |delta| {
                        log.borrow_mut().push((name, delta.x, delta.y));
                        Handled::Yes
                    })
            };
            panel()
                .direction(Direction::Row)
                .child(half("left"))
                .child(half("right"))
        };
        run::run(WindowOptions::default(), view).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 200, 200, 2.0);
    host.started(1);
    host.frame(1, 0);
    (host, turned)
}

#[test]
fn a_wheel_scrolls_what_is_under_it_before_the_mouse_ever_moved() {
    let (mut host, turned) = halves();
    host.motion(1, wheel(&[40.0, 60.0, 0.0, 128.0, 0.0]));
    host.motion(1, wheel(&[140.0, 60.0, 64.0, 0.0, 0.0]));
    host.motion(1, wheel(&[140.0, 60.0, 0.0, 0.0, 0.0]));
    assert_eq!(turned.take(), [("left", 0.0, 64.0), ("right", 32.0, 0.0)]);
}

#[test]
fn a_wheel_goes_sideways_while_its_own_event_has_shift() {
    const SHIFT: i32 = 1;
    let down = [40.0, 60.0, 0.0, 128.0, 0.0];
    let (sideways, straight) = (("left", 64.0, 0.0), ("left", 0.0, 64.0));
    let (mut host, turned) = halves();
    let turn = |host: &mut Host, buttons| {
        host.motion(
            1,
            Motion {
                buttons,
                ..wheel(&down)
            },
        );
        turned.take()
    };
    let key = |host: &mut Host, action, state| {
        host.key(1, wire::FROM_KEYS, action, 59, state, 0);
    };
    host.focus(1, true);
    key(&mut host, 0, SHIFT);
    assert_eq!(turn(&mut host, SHIFT), [sideways]);
    host.focus(1, false);
    assert_eq!(turn(&mut host, 0), [straight], "it was let go elsewhere");
    assert_eq!(turn(&mut host, SHIFT), [sideways], "it was pressed there");
    assert_eq!(turn(&mut host, 0), [straight], "and let go there");
    host.focus(1, true);
    key(&mut host, 0, SHIFT);
    assert_eq!(turn(&mut host, 0), [straight], "the event knows better");
    assert_eq!(turn(&mut host, SHIFT), [sideways]);
}

/// What the app under test heard.
#[derive(Clone, Default)]
struct Heard {
    offset: Rc<Cell<f32>>,
    log: Rc<RefCell<Vec<&'static str>>>,
}

/// A list that a finger scrolls by up to 2000 logical pixels, filled by a
/// button, on a phone with two pixels per logical pixel. Its clock begins at
/// zero.
struct List {
    host: Host,
    heard: Heard,
    began: Instant,
}

impl List {
    fn new() -> List {
        let heard = Heard::default();
        let told = heard.clone();
        let main = move || {
            let Heard { offset: at, log } = told.clone();
            let view = move || {
                let offset = RwSignal::new(0.0_f32);
                let (read, at) = (offset.clone(), Rc::clone(&at));
                let [press, down, cancel, held, back] = [(); 5].map(|()| Rc::clone(&log));
                panel()
                    .width(px(100.0))
                    .height(px(100.0))
                    .on_back(move || back.borrow_mut().push("back"))
                    .on_pan(
                        move || Rect::new(0.0, -read.get(), 0.0, 2000.0 - read.get()),
                        move |step| {
                            offset.update(|offset| {
                                *offset = (*offset + step.y).clamp(0.0, 2000.0);
                                at.set(*offset);
                            });
                        },
                    )
                    .child(
                        panel()
                            .width(px(100.0))
                            .height(px(100.0))
                            .on_press(move || press.borrow_mut().push("press"))
                            .on_pointer_down(move |_| down.borrow_mut().push("down"))
                            .on_pointer_cancel(move || cancel.borrow_mut().push("cancel"))
                            .on_long_press(move |_| held.borrow_mut().push("long")),
                    )
            };
            run::run_with(WindowOptions::default(), view, |_| {}).expect("the options are sound");
        };
        let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
        host.wakes(0).expect("a descriptor");
        let began = Instant::now();
        host.create(1, 200, 200, 2.0);
        host.started(1);
        host.frame(1, 0);
        List { host, heard, began }
    }

    fn now(&self) -> i64 {
        self.began.elapsed().as_nanos() as i64
    }

    fn refresh(&mut self) {
        self.host.frame(1, self.now());
    }

    /// Reports a finger that is at `y` physical pixels at each of the times.
    fn finger(&mut self, action: i32, which: i32, samples: &[(i64, f32)]) {
        self.tool(FINGER, 0, (action, which), samples);
    }

    fn tool(
        &mut self,
        tool: i32,
        buttons: i32,
        (action, which): (i32, i32),
        samples: &[(i64, f32)],
    ) {
        let times: Vec<_> = samples.iter().map(|(time, _)| *time).collect();
        let axes: Vec<_> = samples
            .iter()
            .flat_map(|(_, y)| [100.0, *y, 1.0, 0.0, 0.0])
            .collect();
        let motion = Motion {
            action,
            which,
            buttons,
            who: &[0, tool],
            times: &times,
            axes: &axes,
        };
        self.host.motion(1, motion);
        self.refresh();
    }

    fn heard(&self) -> Vec<&'static str> {
        self.heard.log.take()
    }
}

#[test]
fn a_finger_scrolls_a_list_of_buttons_and_presses_none() {
    let mut list = List::new();
    let now = list.now();
    list.finger(wire::DOWN, 0, &[(now, 180.0)]);
    list.finger(wire::MOVED, -1, &[(now, 160.0), (now, 140.0), (now, 100.0)]);
    list.finger(wire::CANCEL, -1, &[(now, 100.0)]);
    assert!(list.heard.offset.get() > 30.0);
    assert!(list.heard().is_empty());

    list.finger(wire::DOWN, 0, &[(now, 100.0)]);
    list.finger(wire::UP, 0, &[(now, 100.0)]);
    assert_eq!(list.heard(), ["down", "press"]);
}

#[test]
fn a_finger_that_the_system_takes_presses_nothing() {
    let mut list = List::new();
    let now = list.now();
    list.finger(wire::DOWN, 0, &[(now, 100.0)]);
    list.finger(wire::CANCEL, -1, &[(now, 100.0)]);
    list.finger(wire::UP, 0, &[(now, 100.0)]);
    assert!(list.heard().is_empty());
}

#[test]
fn a_back_gesture_from_the_edge_goes_back_and_presses_nothing() {
    for finishes in [true, false] {
        let mut list = List::new();
        let now = list.now();
        list.finger(wire::DOWN, 0, &[(now, 100.0)]);
        list.finger(wire::MOVED, -1, &[(now, 104.0)]);
        list.host.back_moves(1, 0.0, 0);
        list.finger(wire::CANCEL, -1, &[(now, 104.0)]);
        list.host.back_moves(1, 0.4, 0);
        list.refresh();
        if finishes {
            list.host.back(1);
        } else {
            list.host.back_stops(1);
        }
        list.refresh();
        let heard: &[_] = if finishes { &["back"] } else { &[] };
        assert_eq!(list.heard(), heard);
        list.finger(wire::DOWN, 0, &[(now, 100.0)]);
        list.finger(wire::UP, 0, &[(now, 100.0)]);
        assert_eq!(list.heard(), ["down", "press"], "the next finger presses");
    }
}

#[test]
fn a_finger_from_another_view_scrolls_by_the_way_it_has_made() {
    let mut list = List::new();
    let now = list.now();
    let way: [(i64, f32); 3] = [(now, 180.0), (now + 1, 160.0), (now + 2, 120.0)];
    list.finger(wire::HANDED, 0, &way);
    let handed = list.heard.offset.get();
    list.finger(wire::MOVED, -1, &[(now + 3, 100.0)]);
    assert_eq!(list.heard.offset.get() - handed, 10.0);

    let mut whole = List::new();
    whole.finger(wire::DOWN, 0, &way[..1]);
    whole.finger(wire::MOVED, -1, &way[1..]);
    assert_eq!(whole.heard.offset.get(), handed);

    list.finger(wire::UP, 0, &[(now + 3, 100.0)]);
    assert!(list.heard().is_empty());
}

#[test]
fn the_times_of_android_give_a_lifted_finger_its_speed() {
    let mut list = List::new();
    thread::sleep(Duration::from_millis(60));
    let now = list.now();
    let at = |step: i64| {
        (
            now - 50_000_000 + step * 10_000_000,
            180.0 - 2.0 * step as f32,
        )
    };
    list.finger(wire::DOWN, 0, &[(at(0).0, 200.0)]);
    list.finger(wire::MOVED, -1, &[at(0), at(1), at(2), at(3), at(4), at(5)]);
    list.finger(wire::UP, 0, &[at(5)]);
    let lifted = list.heard.offset.get();
    for _ in 0..5 {
        thread::sleep(Duration::from_millis(10));
        list.refresh();
    }
    let gone = list.heard.offset.get() - lifted;
    assert!(gone > 0.0 && gone < 20.0, "it went {gone}");
}

#[test]
fn a_mouse_presses_again_after_the_view_took_its_press_away() {
    let mut list = List::new();
    let now = [(list.now(), 100.0)];
    list.tool(MOUSE, 1, (wire::DOWN, 0), &now);
    list.host.stopped(1);
    assert_eq!(list.heard(), ["down", "cancel"]);
    list.host.started(1);
    list.refresh();
    list.tool(MOUSE, 1, (wire::DOWN, 0), &now);
    list.tool(MOUSE, 0, (wire::UP, 0), &now);
    assert_eq!(list.heard(), ["down", "press"]);
}

#[test]
fn a_long_press_takes_the_time_that_android_says() {
    let mut list = List::new();
    list.host.long_press(30);
    let now = list.now();
    list.finger(wire::DOWN, 0, &[(now, 100.0)]);
    thread::sleep(Duration::from_millis(40));
    list.host.woke();
    assert_eq!(list.heard(), ["down", "long"]);
}

#[test]
fn a_view_that_no_longer_shows_the_app_reports_no_pointer() {
    let mut list = List::new();
    let now = list.now();
    list.host.create(2, 200, 200, 2.0);
    list.host.started(2);
    list.finger(wire::DOWN, 0, &[(now, 100.0)]);
    list.finger(wire::UP, 0, &[(now, 100.0)]);
    assert!(list.heard().is_empty());
}
