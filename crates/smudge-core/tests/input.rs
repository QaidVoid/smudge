//! Behavior tests for the input event model.
//!
//! Events are handled between frames, so the test injects them and reads the
//! state the app records for its routing.

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{
    Handled, InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, event_time,
};
use smudge_core::semantics::Role;
use smudge_core::timer;
use smudge_core::widget::panel;
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

/// An app with a one-panel tree, at a scale of one.
fn app() -> App {
    app_with(panel)
}

/// An app showing what `build` returns, at a scale of one.
fn app_with<E: IntoElement>(build: impl FnOnce() -> E) -> App {
    App::new(
        AppConfig {
            viewport: Size {
                width: 200.0,
                height: 100.0,
            },
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        build,
    )
}

#[test]
fn pointer_events_move_the_recorded_position() {
    let mut app = app();
    assert_eq!(app.pointer_position(), Point::default());

    let position = Point { x: 12.5, y: 30.0 };
    app.handle_event(InputEvent::pointer_moved(position));
    assert_eq!(app.pointer_position(), position);

    let release = Point { x: 40.0, y: 8.0 };
    app.handle_event(InputEvent::pointer_up(release, PointerButton::Primary));
    assert_eq!(app.pointer_position(), release);
}

#[test]
fn key_events_move_the_recorded_modifiers() {
    let mut app = app();
    assert_eq!(app.modifiers(), Modifiers::default());

    let modifiers = Modifiers {
        shift: true,
        alt: true,
        ..Modifiers::default()
    };
    app.handle_event(InputEvent::Key(KeyEvent {
        key: Key::Character(String::from("A")),
        pressed: true,
        repeat: false,
        modifiers,
        text: Some(String::from("A")),
    }));
    assert_eq!(app.modifiers(), modifiers);

    app.handle_event(InputEvent::Key(KeyEvent {
        key: Key::Character(String::from("a")),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: Some(String::from("a")),
    }));
    assert_eq!(app.modifiers(), Modifiers::default());
}

#[test]
fn an_app_frame_runs_after_an_event() {
    let mut app = app();
    app.frame();
    assert_eq!(app.stats().damage_rects, 1, "the first frame is full");
    app.frame();
    assert_eq!(app.stats().damage_rects, 0);

    app.handle_event(InputEvent::pointer_moved(Point { x: 5.0, y: 5.0 }));
    app.frame();
    assert_eq!(
        app.stats().damage_rects,
        0,
        "an event alone changes no pixels"
    );
}

#[test]
fn wheel_and_focus_events_change_nothing_recorded() {
    let mut app = app();
    let position = Point { x: 7.0, y: 9.0 };
    app.handle_event(InputEvent::pointer_moved(position));

    app.handle_event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 120.0 },
    });
    app.handle_event(InputEvent::pointer_left());
    app.handle_event(InputEvent::WindowFocus(false));
    app.handle_event(InputEvent::ImeCommit {
        text: String::from("smudge"),
    });

    assert_eq!(app.pointer_position(), position);
    assert_eq!(app.modifiers(), Modifiers::default());
}

#[test]
fn events_between_frames_do_not_disturb_the_frame() {
    let mut app = app();
    app.handle_event(InputEvent::pointer_down(
        Point { x: 3.0, y: 3.0 },
        PointerButton::Primary,
    ));
    let first = app.frame();
    assert!(first.full, "the first frame repaints the whole surface");
    assert!(app.frame().damage.is_empty());
}

#[test]
fn a_modifiers_event_changes_the_recorded_modifiers() {
    let mut app = app();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    app.handle_event(InputEvent::ModifiersChanged(shift));

    assert_eq!(
        app.modifiers(),
        shift,
        "a click after pressing Shift must see Shift held, even when the \
         platform reported Shift after its key event"
    );
}

#[test]
fn an_accessible_step_presses_plain_arrows_and_keeps_the_held_modifiers() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&heard);
    let mut app = app_with(move || {
        panel()
            .child(panel().role(Role::Slider).focusable().on_key(move |event| {
                record
                    .borrow_mut()
                    .push((event.key.clone(), event.pressed, event.modifiers));
                Handled::Yes
            }))
            .child(panel().role(Role::Label))
    });
    app.frame();
    let id_of = |app: &App, role| {
        app.semantics_nodes()
            .into_iter()
            .find(|node| node.role == role)
            .expect("the node shows")
            .id
    };
    let (slider, label) = (id_of(&app, Role::Slider), id_of(&app, Role::Label));
    let held = Modifiers {
        shift: true,
        control: true,
        ..Modifiers::default()
    };
    app.handle_event(InputEvent::ModifiersChanged(held));

    assert!(!app.step_value(label, true));
    assert_eq!(app.modifiers(), held);
    assert!(heard.borrow().is_empty());
    for (up, key) in [(true, Key::ArrowUp), (false, Key::ArrowDown)] {
        assert!(app.step_value(slider, up));
        assert_eq!(app.modifiers(), held);
        assert_eq!(
            heard.take(),
            [
                (key.clone(), true, Modifiers::default()),
                (key, false, Modifiers::default()),
            ]
        );
    }
    app.handle_event(InputEvent::ModifiersChanged(Modifiers::default()));
    assert!(app.step_value(slider, true));
    assert_eq!(app.modifiers(), Modifiers::default());
}

/// A press of the mouse at the origin that the device saw at `time`, or that
/// has no time.
fn press_at(time: Option<Instant>) -> InputEvent {
    InputEvent::PointerDown {
        position: Point::default(),
        button: PointerButton::Primary,
        pointer: time.map_or(Pointer::MOUSE, |time| Pointer::MOUSE.with_time(time)),
    }
}

#[test]
fn a_handler_reads_when_its_event_happened() {
    let seen = Rc::new(Cell::new(None));
    let heard = Rc::clone(&seen);
    let mut app = app_with(move || {
        panel().on_pointer_down(move |_| heard.set(Some((event_time(), timer::now()))))
    });
    app.frame();
    let long_ago = Instant::now() - Duration::from_secs(60);
    app.handle_event(press_at(Some(long_ago)));
    assert_eq!(seen.take().map(|(time, _)| time), Some(long_ago));
    app.handle_event(InputEvent::pointer_up(
        Point::default(),
        PointerButton::Primary,
    ));

    app.handle_event(press_at(None));
    let (time, now) = seen.take().expect("a press");
    assert!(now - time < Duration::from_secs(30), "the clock's time");
    assert!(
        event_time() > long_ago + Duration::from_secs(30),
        "no event is left"
    );
}

#[test]
fn an_event_inside_another_gives_its_time_back() {
    let long_ago = Instant::now() - Duration::from_secs(60);
    let earlier = long_ago - Duration::from_secs(60);
    for breaks in [false, true] {
        for inner_time in [Some(earlier), None] {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let (outer, within) = (Rc::clone(&seen), Rc::clone(&seen));
            let inner = RefCell::new(app_with(move || {
                panel().on_pointer_down(move |_| {
                    within.borrow_mut().push(event_time());
                    assert!(!breaks, "the handler breaks");
                })
            }));
            inner.borrow_mut().frame();
            let mut app = app_with(move || {
                panel().on_pointer_down(move |_| {
                    let press = || inner.borrow_mut().handle_event(press_at(inner_time));
                    let ended = catch_unwind(AssertUnwindSafe(press));
                    assert_eq!(ended.is_err(), breaks);
                    outer.borrow_mut().push(event_time());
                })
            });
            app.frame();
            app.handle_event(press_at(Some(long_ago)));
            let seen = seen.borrow();
            assert_eq!(seen.len(), 2);
            match inner_time {
                Some(time) => assert_eq!(seen[0], time),
                None => assert!(seen[0] > long_ago + Duration::from_secs(30), "the clock"),
            }
            assert_eq!(seen[1], long_ago, "the outer event goes on");
        }
    }
}
