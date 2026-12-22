//! Tests for the translation of windowing system events into input events.
//!
//! Most winit events cannot be constructed outside winit, so key and modifier
//! translation is tested on the pure functions, and the events winit does
//! allow constructing go through the translator itself.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::dropped_file::DroppedFile;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{
    GesturePhase, InputEvent, Key, Modifiers, Pointer, PointerButton, PointerId, PointerKind,
};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{text_area, text_input};
use winit::dpi::PhysicalPosition;
use winit::event::{
    DeviceId, ElementState, Force, Ime, MouseButton, MouseScrollDelta, Touch, TouchPhase,
    WindowEvent,
};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

use super::{EventTranslator, key_name, translate_modifiers};

/// Sends `event` through `translator` into `harness` and returns how many
/// input events it became.
fn send(harness: &mut Harness, translator: &mut EventTranslator, event: Ime) -> usize {
    let inputs = translator.window_event(&WindowEvent::Ime(event), 1.0);
    let count = inputs.len();
    for input in inputs {
        harness.event(input);
    }
    harness.frame();
    count
}

#[test]
fn an_input_method_that_stops_cancels_the_preedit_of_the_focused_editor() {
    smudge_text::TextSystem::bundled_only().install();
    let command = Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    for multiline in [false, true] {
        let value = RwSignal::new(String::new());
        let mut harness = Harness::new(240.0, 80.0, 1.0, || {
            if multiline {
                text_area(value.clone()).autofocus().into_any()
            } else {
                text_input(value.clone()).autofocus().into_any()
            }
        });
        let mut translator = EventTranslator::new();
        harness.frame();
        harness.type_text("a");
        harness.frame();
        let area = harness.app().ime_area();

        assert_eq!(send(&mut harness, &mut translator, Ime::Enabled), 0);
        send(
            &mut harness,
            &mut translator,
            Ime::Preedit(String::from("候補"), Some((3, 6))),
        );
        assert_ne!(harness.app().ime_area(), area);
        assert_eq!(send(&mut harness, &mut translator, Ime::Disabled), 1);
        assert_eq!(harness.app().ime_area(), area);
        assert_eq!(value.get(), "a");
        assert_eq!(send(&mut harness, &mut translator, Ime::Disabled), 0);

        harness.press_key_with(Key::Character(String::from("z")), command);
        harness.frame();
        assert_eq!(value.get(), "", "undo reaches the typed letter");
        harness.type_text("b");
        harness.frame();
        assert_eq!(value.get(), "b");
    }
}

#[test]
fn an_input_method_that_stops_after_a_finished_composition_changes_nothing() {
    smudge_text::TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let mut harness = Harness::new(240.0, 80.0, 1.0, || text_input(value.clone()).autofocus());
    let mut translator = EventTranslator::new();
    harness.frame();
    for finish in [
        Ime::Commit(String::from("候")),
        Ime::Preedit(String::new(), None),
    ] {
        send(&mut harness, &mut translator, Ime::Enabled);
        send(
            &mut harness,
            &mut translator,
            Ime::Preedit(String::from("候"), Some((3, 3))),
        );
        send(
            &mut harness,
            &mut translator,
            Ime::Preedit(String::new(), None),
        );
        send(&mut harness, &mut translator, finish);
        assert_eq!(value.get(), "候");
        assert_eq!(send(&mut harness, &mut translator, Ime::Disabled), 0);
        assert_eq!(send(&mut harness, &mut translator, Ime::Disabled), 0);
        assert_eq!(value.get(), "候");
    }
}

#[test]
fn an_input_method_that_stops_after_a_focus_change_leaves_the_next_editor_alone() {
    smudge_text::TextSystem::bundled_only().install();
    let first = RwSignal::new(String::from("one"));
    let second = RwSignal::new(String::from("two"));
    let mut harness = Harness::new(240.0, 80.0, 1.0, || {
        panel().column().children([
            text_input(first.clone()).autofocus(),
            text_input(second.clone()),
        ])
    });
    let mut translator = EventTranslator::new();
    harness.frame();
    send(
        &mut harness,
        &mut translator,
        Ime::Preedit(String::from("候"), Some((3, 3))),
    );
    harness.press_key(Key::Tab);
    harness.frame();
    harness.type_text("X");
    harness.frame();
    send(&mut harness, &mut translator, Ime::Disabled);
    assert_eq!(send(&mut harness, &mut translator, Ime::Disabled), 0);
    harness.type_text("Y");
    harness.frame();
    assert_eq!(first.get(), "one");
    assert!(second.get().contains("XY"));
    assert_eq!(second.get().len(), 5);
}

#[test]
fn cursor_position_at_scale_two_is_logical() {
    let mut translator = EventTranslator::new();
    let event = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(20.0, 40.0),
    };

    let translated = translator.translate(&event, 2.0);

    assert_eq!(
        translated,
        Some(InputEvent::pointer_moved(Point { x: 10.0, y: 20.0 }))
    );
}

#[test]
fn a_line_wheel_delta_becomes_logical_pixels_positive_for_scrolling_down() {
    let mut translator = EventTranslator::new();
    let event = WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::LineDelta(0.0, 3.0),
        phase: TouchPhase::Moved,
    };

    let translated = translator.translate(&event, 1.0);

    assert_eq!(
        translated,
        Some(InputEvent::Wheel {
            delta: Point { x: 0.0, y: -120.0 },
        })
    );
}

#[test]
fn a_pixel_wheel_delta_loses_the_scale_and_is_positive_for_scrolling_down() {
    let mut translator = EventTranslator::new();
    let event = WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(40.0, -20.0)),
        phase: TouchPhase::Moved,
    };

    let translated = translator.translate(&event, 2.0);

    assert_eq!(
        translated,
        Some(InputEvent::Wheel {
            delta: Point { x: -20.0, y: 10.0 },
        })
    );
}

#[test]
fn a_button_press_carries_the_last_cursor_position() {
    let mut translator = EventTranslator::new();
    let moved = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(10.0, 12.0),
    };
    translator.translate(&moved, 2.0);
    let pressed = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Pressed,
        button: MouseButton::Left,
    };

    let translated = translator.translate(&pressed, 2.0);

    assert_eq!(
        translated,
        Some(InputEvent::pointer_down(
            Point { x: 5.0, y: 6.0 },
            PointerButton::Primary
        ))
    );
}

#[test]
fn a_button_press_without_a_cursor_position_is_dropped() {
    let mut translator = EventTranslator::new();
    let pressed = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Pressed,
        button: MouseButton::Left,
    };

    assert_eq!(translator.translate(&pressed, 1.0), None);
}

#[test]
fn every_mouse_button_reaches_the_app() {
    let mut translator = EventTranslator::new();
    let moved = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(1.0, 1.0),
    };
    translator.translate(&moved, 1.0);
    for (button, expected) in [
        (MouseButton::Right, PointerButton::Secondary),
        (MouseButton::Middle, PointerButton::Middle),
        (MouseButton::Back, PointerButton::Back),
        (MouseButton::Forward, PointerButton::Forward),
        (MouseButton::Other(8), PointerButton::Other(8)),
    ] {
        let pressed = WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Pressed,
            button,
        };
        assert_eq!(
            translator.translate(&pressed, 1.0),
            Some(InputEvent::pointer_down(Point { x: 1.0, y: 1.0 }, expected))
        );
    }
}

#[test]
fn the_pointer_leaving_the_window_is_an_event() {
    let mut translator = EventTranslator::new();

    assert_eq!(
        translator.translate(
            &WindowEvent::CursorLeft {
                device_id: DeviceId::dummy()
            },
            1.0
        ),
        Some(InputEvent::pointer_left())
    );
}

#[test]
fn window_focus_and_ime_commit_reach_the_app() {
    let mut translator = EventTranslator::new();

    assert_eq!(
        translator.translate(&WindowEvent::Focused(true), 1.0),
        Some(InputEvent::WindowFocus(true))
    );
    assert_eq!(
        translator.translate(&WindowEvent::Ime(Ime::Commit(String::from("smudge"))), 1.0,),
        Some(InputEvent::ImeCommit {
            text: String::from("smudge"),
        })
    );
}

#[test]
fn keys_translate_by_meaning() {
    assert_eq!(
        key_name(&WinitKey::Character(String::from("x").into())),
        Key::Character(String::from("x"))
    );
    assert_eq!(key_name(&WinitKey::Named(NamedKey::Enter)), Key::Enter);
    assert_eq!(
        key_name(&WinitKey::Named(NamedKey::Backspace)),
        Key::Backspace
    );
    assert_eq!(key_name(&WinitKey::Named(NamedKey::PageUp)), Key::PageUp);
    assert_eq!(key_name(&WinitKey::Named(NamedKey::F5)), Key::Function(5));
    assert_eq!(
        key_name(&WinitKey::Named(NamedKey::ContextMenu)),
        Key::ContextMenu
    );
    assert_eq!(key_name(&WinitKey::Named(NamedKey::F35)), Key::Other);
    assert_eq!(key_name(&WinitKey::Dead(None)), Key::Other);
}

#[test]
fn modifiers_translate_bit_for_bit() {
    let state = ModifiersState::SHIFT | ModifiersState::CONTROL | ModifiersState::SUPER;

    assert_eq!(
        translate_modifiers(state),
        Modifiers {
            shift: true,
            control: true,
            alt: false,
            meta: true,
        }
    );
}

#[test]
fn a_modifiers_change_reaches_the_app_as_its_own_event() {
    let mut translator = EventTranslator::new();
    let event = WindowEvent::ModifiersChanged(winit::event::Modifiers::from(ModifiersState::SHIFT));

    assert_eq!(
        translator.translate(&event, 1.0),
        Some(InputEvent::ModifiersChanged(Modifiers {
            shift: true,
            ..Modifiers::default()
        }))
    );
}

#[test]
fn hovered_files_of_one_drag_gather_into_one_hover() {
    let mut translator = EventTranslator::new();

    for name in ["/tmp/a.txt", "/tmp/b.txt"] {
        assert!(
            translator
                .window_event(&WindowEvent::HoveredFile(name.into()), 1.0)
                .is_empty()
        );
    }

    assert_eq!(
        translator.flush(),
        Some(InputEvent::FileHovered {
            files: vec![
                DroppedFile::from_path("/tmp/a.txt"),
                DroppedFile::from_path("/tmp/b.txt")
            ],
            position: Point { x: 0.0, y: 0.0 },
        })
    );
    assert_eq!(translator.flush(), None);
}

#[test]
fn dropped_files_of_one_drag_gather_into_one_drop() {
    let mut translator = EventTranslator::new();

    for name in ["/tmp/a.txt", "/tmp/b.txt"] {
        assert!(
            translator
                .window_event(&WindowEvent::DroppedFile(name.into()), 1.0)
                .is_empty()
        );
    }

    assert_eq!(
        translator.flush(),
        Some(InputEvent::FileDropped {
            files: vec![
                DroppedFile::from_path("/tmp/a.txt"),
                DroppedFile::from_path("/tmp/b.txt")
            ],
            position: Point { x: 0.0, y: 0.0 },
        })
    );
}

#[test]
fn a_drag_interrupted_by_another_event_reports_before_it() {
    let mut translator = EventTranslator::new();
    let moved = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(30.0, 40.0),
    };

    translator
        .window_event(&WindowEvent::HoveredFile("/tmp/a.txt".into()), 1.0)
        .is_empty();

    let translated = translator.window_event(&moved, 1.0);

    assert_eq!(
        translated,
        vec![
            InputEvent::FileHovered {
                files: vec![DroppedFile::from_path("/tmp/a.txt")],
                position: Point { x: 0.0, y: 0.0 },
            },
            InputEvent::pointer_moved(Point { x: 30.0, y: 40.0 }),
        ]
    );
    assert_eq!(translator.flush(), None);
}

#[test]
fn a_drop_after_a_reported_hover_reports_the_hover_first() {
    let mut translator = EventTranslator::new();

    translator
        .window_event(&WindowEvent::HoveredFile("/tmp/a.txt".into()), 1.0)
        .is_empty();
    assert_eq!(
        translator.flush(),
        Some(InputEvent::FileHovered {
            files: vec![DroppedFile::from_path("/tmp/a.txt")],
            position: Point { x: 0.0, y: 0.0 },
        })
    );

    translator
        .window_event(&WindowEvent::DroppedFile("/tmp/a.txt".into()), 1.0)
        .is_empty();

    assert_eq!(
        translator.flush(),
        Some(InputEvent::FileDropped {
            files: vec![DroppedFile::from_path("/tmp/a.txt")],
            position: Point { x: 0.0, y: 0.0 },
        })
    );
    assert_eq!(translator.flush(), None);
}

#[test]
fn a_cancellation_of_an_unreported_hover_reaches_no_app() {
    let mut translator = EventTranslator::new();

    translator
        .window_event(&WindowEvent::HoveredFile("/tmp/a.txt".into()), 1.0)
        .is_empty();

    assert!(
        translator
            .window_event(&WindowEvent::HoveredFileCancelled, 1.0)
            .is_empty()
    );
    assert_eq!(translator.flush(), None);
}

#[test]
fn a_reported_hover_hears_its_cancellation() {
    let mut translator = EventTranslator::new();

    translator
        .window_event(&WindowEvent::HoveredFile("/tmp/a.txt".into()), 1.0)
        .is_empty();
    assert!(translator.flush().is_some());

    assert_eq!(
        translator.window_event(&WindowEvent::HoveredFileCancelled, 1.0),
        [InputEvent::FileHoverCancelled]
    );
}

#[test]
fn a_drop_in_the_same_batch_reports_the_hover_before_it() {
    let mut translator = EventTranslator::new();

    translator
        .window_event(&WindowEvent::HoveredFile("/tmp/a.txt".into()), 1.0)
        .is_empty();
    let translated = translator.window_event(&WindowEvent::DroppedFile("/tmp/a.txt".into()), 1.0);

    assert_eq!(
        translated,
        [InputEvent::FileHovered {
            files: vec![DroppedFile::from_path("/tmp/a.txt")],
            position: Point { x: 0.0, y: 0.0 },
        }]
    );
    assert_eq!(
        translator.flush(),
        Some(InputEvent::FileDropped {
            files: vec![DroppedFile::from_path("/tmp/a.txt")],
            position: Point { x: 0.0, y: 0.0 },
        })
    );
}

#[test]
fn a_cancellation_after_a_reported_drop_reaches_no_app() {
    let mut translator = EventTranslator::new();

    translator
        .window_event(&WindowEvent::DroppedFile("/tmp/a.txt".into()), 1.0)
        .is_empty();
    assert!(translator.flush().is_some());

    assert!(
        translator
            .window_event(&WindowEvent::HoveredFileCancelled, 1.0)
            .is_empty()
    );
}

#[test]
fn a_drop_reports_at_the_last_pointer_position() {
    let mut translator = EventTranslator::new();
    let moved = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(90.0, 120.0),
    };
    translator.window_event(&moved, 3.0).is_empty();

    translator
        .window_event(&WindowEvent::DroppedFile("/tmp/a.txt".into()), 3.0)
        .is_empty();

    assert_eq!(
        translator.flush(),
        Some(InputEvent::FileDropped {
            files: vec![DroppedFile::from_path("/tmp/a.txt")],
            position: Point { x: 30.0, y: 40.0 },
        })
    );
}

#[test]
fn an_input_method_that_stops_after_the_window_lost_the_focus_clears_nothing_more() {
    let mut translator = EventTranslator::new();
    let preedit = WindowEvent::Ime(Ime::Preedit(String::from("候"), Some((3, 3))));
    translator.window_event(&preedit, 1.0);
    assert_eq!(
        translator.window_event(&WindowEvent::Focused(false), 1.0),
        [InputEvent::WindowFocus(false)]
    );
    assert_eq!(
        translator.window_event(&WindowEvent::Ime(Ime::Disabled), 1.0),
        []
    );
}

#[test]
fn a_forgotten_composition_is_not_cleared_when_the_input_method_stops() {
    let mut translator = EventTranslator::new();
    let preedit = WindowEvent::Ime(Ime::Preedit(String::from("候"), Some((3, 3))));
    let stopped = WindowEvent::Ime(Ime::Disabled);
    translator.window_event(&preedit, 1.0);
    translator.forget_composition();
    assert_eq!(translator.window_event(&stopped, 1.0), []);
    translator.window_event(&preedit, 1.0);
    assert_eq!(translator.window_event(&stopped, 1.0).len(), 1);
}

/// A touch event of the finger the device calls `id`, at `x`.
fn touch(id: u64, phase: TouchPhase, x: f64) -> WindowEvent {
    WindowEvent::Touch(Touch {
        device_id: DeviceId::dummy(),
        phase,
        location: PhysicalPosition::new(x, 40.0),
        force: Some(Force::Normalized(0.5)),
        id,
    })
}

#[test]
fn a_finger_goes_down_moves_and_comes_up_under_one_id() {
    let mut translator = EventTranslator::new();
    let pointer = Pointer::touch(PointerId(1)).with_pressure(0.5);
    let button = PointerButton::Primary;
    let at = |x| Point { x, y: 20.0 };
    assert_eq!(
        translator.translate(&touch(0, TouchPhase::Started, 20.0), 2.0),
        Some(InputEvent::PointerDown {
            position: at(10.0),
            button,
            pointer
        })
    );
    assert_eq!(
        translator.translate(&touch(0, TouchPhase::Moved, 30.0), 2.0),
        Some(InputEvent::PointerMoved {
            position: at(15.0),
            pointer
        })
    );
    assert_eq!(
        translator.translate(&touch(0, TouchPhase::Ended, 30.0), 2.0),
        Some(InputEvent::PointerUp {
            position: at(15.0),
            button,
            pointer
        })
    );
    assert_eq!(
        translator.translate(&touch(0, TouchPhase::Moved, 30.0), 2.0),
        None
    );
}

#[test]
fn a_cancelled_finger_is_not_released_and_a_new_one_gets_its_own_id() {
    let mut translator = EventTranslator::new();
    translator.translate(&touch(7, TouchPhase::Started, 20.0), 1.0);
    let Some(InputEvent::PointerDown { pointer, .. }) =
        translator.translate(&touch(8, TouchPhase::Started, 20.0), 1.0)
    else {
        panic!("a second finger comes down");
    };
    assert_eq!(
        (pointer.id, pointer.kind),
        (PointerId(2), PointerKind::Touch)
    );
    let Some(InputEvent::PointerCancelled { pointer }) =
        translator.translate(&touch(7, TouchPhase::Cancelled, 20.0), 1.0)
    else {
        panic!("a cancelled finger is reported as cancelled");
    };
    assert_eq!(pointer.id, PointerId(1));
    let Some(InputEvent::PointerDown { pointer, .. }) =
        translator.translate(&touch(7, TouchPhase::Started, 20.0), 1.0)
    else {
        panic!("the finger comes down again");
    };
    assert_eq!(pointer.id, PointerId(3));
}

#[test]
fn a_pinch_becomes_one_event_with_its_phase_and_factor() {
    let mut translator = EventTranslator::new();
    let pinch = |delta, phase| WindowEvent::PinchGesture {
        device_id: DeviceId::dummy(),
        delta,
        phase,
    };
    let told = [
        (0.25, TouchPhase::Moved, GesturePhase::Changed, 1.25),
        (f64::NAN, TouchPhase::Ended, GesturePhase::Ended, 1.0),
        (0.0, TouchPhase::Cancelled, GesturePhase::Cancelled, 1.0),
    ];
    for (delta, from, phase, scale) in told {
        assert_eq!(
            translator.window_event(&pinch(delta, from), 1.0),
            [InputEvent::Pinch { phase, scale }]
        );
    }
}

#[test]
fn a_touchpad_pan_loses_the_scale() {
    let mut translator = EventTranslator::new();
    let event = WindowEvent::PanGesture {
        device_id: DeviceId::dummy(),
        delta: PhysicalPosition::new(10.0, -4.0),
        phase: TouchPhase::Started,
    };
    assert_eq!(
        translator.translate(&event, 2.0),
        Some(InputEvent::Pan {
            phase: GesturePhase::Started,
            delta: Point { x: 5.0, y: -2.0 },
        })
    );
}

#[test]
fn a_finger_that_starts_again_keeps_the_id_whose_end_was_lost() {
    let mut translator = EventTranslator::new();
    let first = translator.translate(&touch(7, TouchPhase::Started, 20.0), 1.0);
    let again = translator.translate(&touch(7, TouchPhase::Started, 20.0), 1.0);
    assert!(first.is_some());
    assert_eq!(first, again);
}

#[test]
fn a_lost_end_does_not_keep_the_next_tap_from_pressing() {
    let presses = Rc::new(Cell::new(0));
    let count = Rc::clone(&presses);
    let mut app = App::new(
        AppConfig {
            viewport: Size {
                width: 100.0,
                height: 100.0,
            },
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || panel().on_press(move || count.set(count.get() + 1)),
    );
    app.frame();
    let mut translator = EventTranslator::new();
    for phase in [TouchPhase::Started, TouchPhase::Started, TouchPhase::Ended] {
        for input in translator.window_event(&touch(7, phase, 20.0), 1.0) {
            app.handle_event(input);
        }
    }
    assert_eq!(presses.get(), 1);
}

#[test]
fn the_cursor_moves_that_echo_a_finger_are_left_out() {
    let cursor = |x| WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(x, 40.0),
    };
    let pressed = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Pressed,
        button: MouseButton::Left,
    };
    let moved = |x| InputEvent::pointer_moved(Point { x, y: 40.0 });
    let mut translator = EventTranslator::new().with_touch_echo(true);
    assert_eq!(translator.window_event(&cursor(5.0), 1.0), []);
    assert_eq!(translator.flush(), Some(moved(5.0)));
    assert_eq!(translator.flush(), None);

    for (phase, x) in [(TouchPhase::Started, 20.0), (TouchPhase::Moved, 30.0)] {
        assert_eq!(translator.window_event(&cursor(x), 1.0), []);
        let [input] = &translator.window_event(&touch(0, phase, x), 1.0)[..] else {
            panic!("only the finger is reported");
        };
        assert!(!matches!(
            input,
            InputEvent::PointerMoved {
                pointer: Pointer::MOUSE,
                ..
            }
        ));
    }
    assert_eq!(translator.flush(), None);

    assert_eq!(translator.window_event(&cursor(50.0), 1.0), []);
    assert_eq!(translator.window_event(&cursor(60.0), 1.0), [moved(50.0)]);
    assert_eq!(
        translator.window_event(&pressed, 1.0),
        [
            moved(60.0),
            InputEvent::pointer_down(Point { x: 60.0, y: 40.0 }, PointerButton::Primary)
        ]
    );
    assert_eq!(translator.window_event(&cursor(70.0), 1.0), []);
    assert_eq!(
        translator.window_event(&touch(1, TouchPhase::Started, 10.0), 1.0)[0],
        moved(70.0),
        "a finger elsewhere is no echo"
    );
}

#[test]
fn a_recycled_buffer_is_filled_again() {
    let mut translator = EventTranslator::new();
    let first = translator.window_event(&touch(0, TouchPhase::Started, 20.0), 1.0);
    let place = first.as_ptr();
    translator.recycle(first);
    let second = translator.window_event(&touch(0, TouchPhase::Moved, 30.0), 1.0);
    assert_eq!((second.as_ptr(), second.len()), (place, 1));
}
