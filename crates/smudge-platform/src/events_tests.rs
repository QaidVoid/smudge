//! Tests for the translation of windowing system events into input events.
//!
//! Key events cannot be constructed outside winit, so key and modifier translation
//! is tested on the pure functions, and everything else goes through the translator
//! itself.

use std::cell::Cell;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use dpi::PhysicalPosition;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::dropped_file::DroppedFile;
use smudge_core::dropped_text::DroppedText;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{
    GesturePhase, InputEvent, Key, Modifiers, Pointer, PointerButton, PointerId, PointerKind,
};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{text_area, text_input};
use winit::data_transfer::{DataTransferId, TransferType, TypeHint, TypedData};
use winit::event::{
    ButtonSource, ElementState, FingerId, Force, Ime, MouseButton, MouseScrollDelta,
    PointerKind as From, PointerSource, ScrollSource, TabletToolButton, TabletToolData,
    TabletToolKind, TabletToolTilt, TouchPhase, WindowEvent,
};
use winit::event_loop::AsyncRequestSerial;
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

use super::{EventTranslator, key_name, translate_modifiers};
use crate::exchange::READ_LIMIT;

/// The mouse at the physical position (`x`, `y`).
fn cursor(x: f64, y: f64) -> WindowEvent {
    WindowEvent::PointerMoved {
        device_id: None,
        position: PhysicalPosition::new(x, y),
        primary: true,
        source: PointerSource::Mouse,
    }
}

/// `button` that goes down at the physical position (`x`, `y`).
fn pressed(button: ButtonSource, x: f64, y: f64) -> WindowEvent {
    WindowEvent::PointerButton {
        device_id: None,
        state: ElementState::Pressed,
        position: PhysicalPosition::new(x, y),
        primary: true,
        button,
        is_macos_activation_click: false,
    }
}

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
    let event = cursor(20.0, 40.0);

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
        device_id: None,
        delta: MouseScrollDelta::LineDelta(0.0, 3.0),
        phase: TouchPhase::Moved,
        source: ScrollSource::Unknown,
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
        device_id: None,
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(40.0, -20.0)),
        phase: TouchPhase::Moved,
        source: ScrollSource::Unknown,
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
fn every_mouse_button_reaches_the_app_where_it_was_pressed() {
    let mut translator = EventTranslator::new();
    for (button, expected) in [
        (MouseButton::Left, PointerButton::Primary),
        (MouseButton::Right, PointerButton::Secondary),
        (MouseButton::Middle, PointerButton::Middle),
        (MouseButton::Back, PointerButton::Back),
        (MouseButton::Forward, PointerButton::Forward),
        (MouseButton::Button8, PointerButton::Other(7)),
    ] {
        assert_eq!(
            translator.translate(&pressed(button.into(), 10.0, 12.0), 2.0),
            Some(InputEvent::pointer_down(Point { x: 5.0, y: 6.0 }, expected))
        );
    }
}

#[test]
fn a_pointer_that_comes_in_moves_to_where_it_does() {
    let entered = |kind| WindowEvent::PointerEntered {
        device_id: None,
        position: PhysicalPosition::new(20.0, 40.0),
        primary: true,
        kind,
    };
    let mut translator = EventTranslator::new();
    assert_eq!(
        translator.translate(&entered(From::Mouse), 2.0),
        Some(InputEvent::pointer_moved(Point { x: 10.0, y: 20.0 }))
    );
    let finger = From::Touch(FingerId::from_raw(1));
    assert_eq!(translator.translate(&entered(finger), 2.0), None);
}

#[test]
fn the_pointer_leaving_the_window_is_an_event() {
    let mut translator = EventTranslator::new();

    assert_eq!(
        translator.translate(
            &WindowEvent::PointerLeft {
                device_id: None,
                position: None,
                primary: true,
                kind: From::Mouse,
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
    let state = ModifiersState::SHIFT | ModifiersState::CONTROL | ModifiersState::META;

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

/// What another app gives of a drag.
#[derive(Debug)]
enum Given {
    /// More is to come.
    Nothing,
    Uris(Vec<String>),
    Text(String),
    /// A type that has no hint.
    Link(String),
}

#[derive(Debug)]
struct NoHint;

impl TransferType for NoHint {
    fn hint(&self) -> Option<TypeHint> {
        None
    }

    fn matches(&self, _other: &dyn TransferType) -> bool {
        false
    }
}

impl TypedData for Given {
    fn type_(&self) -> &dyn TransferType {
        match self {
            Given::Nothing | Given::Uris(_) => &TypeHint::UriList,
            Given::Text(_) => &TypeHint::Plaintext,
            Given::Link(_) => &NoHint,
        }
    }

    fn try_read(&self) -> Option<Box<dyn io::BufRead>> {
        None
    }

    fn try_as_uris(&self) -> io::Result<Vec<String>> {
        match self {
            Given::Nothing => Err(io::ErrorKind::WouldBlock.into()),
            Given::Uris(uris) => Ok(uris.clone()),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    fn try_as_string(&self) -> io::Result<String> {
        match self {
            Given::Text(text) | Given::Link(text) => Ok(text.clone()),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

const DRAG: DataTransferId = DataTransferId::from_raw(7);

fn drag_entered(at: Option<(f64, f64)>) -> WindowEvent {
    WindowEvent::DragEntered {
        id: DRAG,
        position: at.map(Into::into),
    }
}

fn dragged_to(id: DataTransferId, at: (f64, f64)) -> WindowEvent {
    WindowEvent::DragPosition {
        id,
        position: at.into(),
        proposed_action: None,
    }
}

fn dropped() -> WindowEvent {
    WindowEvent::DragDropped {
        id: DRAG,
        proposed_action: None,
    }
}

fn given(content: Given) -> WindowEvent {
    WindowEvent::DataTransferReceived {
        id: DRAG,
        serial: AsyncRequestSerial::get(),
        value: Arc::new(content),
    }
}

fn uris(uris: &[&str]) -> Given {
    Given::Uris(uris.iter().copied().map(String::from).collect())
}

/// The URI and the file of one path that the system the test runs on can have.
fn a_file() -> (&'static str, DroppedFile) {
    if cfg!(windows) {
        return (
            "file:///C:/a%20b.txt",
            DroppedFile::from_path("C:\\a b.txt"),
        );
    }
    (
        "file:///home/a%20b.txt",
        DroppedFile::from_path("/home/a b.txt"),
    )
}

fn hovered(files: &[DroppedFile], x: f32, y: f32) -> InputEvent {
    InputEvent::FileHovered {
        files: files.to_vec(),
        position: Point { x, y },
    }
}

#[test]
fn a_drag_of_files_hovers_and_drops_where_it_is() {
    let (uri, file) = a_file();
    let files = [file];
    let mut translator = EventTranslator::new();
    let mut hear = |event| translator.window_event(&event, 2.0);
    assert_eq!(hear(drag_entered(Some((20.0, 40.0)))), []);
    assert_eq!(hear(given(Given::Nothing)), []);
    assert_eq!(hear(given(uris(&[uri]))), [hovered(&files, 10.0, 20.0)]);
    assert_eq!(hear(dragged_to(DRAG, (20.0, 40.0))), [], "it did not move");
    assert_eq!(
        hear(dragged_to(DRAG, (30.0, 40.0))),
        [hovered(&files, 15.0, 20.0)]
    );
    let dropped_files = InputEvent::FileDropped {
        files: files.to_vec(),
        position: Point { x: 15.0, y: 20.0 },
    };
    assert_eq!(hear(dropped()), [dropped_files]);
    assert_eq!(hear(WindowEvent::DragLeft { id: DRAG }), [], "it is over");
}

#[test]
fn a_drag_hovers_once_its_place_is_known() {
    let (uri, file) = a_file();
    let mut translator = EventTranslator::new();
    let mut hear = |event| translator.window_event(&event, 1.0);
    assert_eq!(hear(drag_entered(None)), []);
    assert_eq!(hear(given(uris(&[uri]))), []);
    assert_eq!(
        hear(dragged_to(DRAG, (0.0, 0.0))),
        [hovered(&[file], 0.0, 0.0)]
    );
}

#[test]
fn a_dragged_text_or_link_hovers_and_drops() {
    let link = DroppedText::from_uri_list("https://example.org/a").unwrap();
    let file = DroppedText::new("file:///a.txt");
    let cases = [
        (
            Given::Text("two\nlines".into()),
            DroppedText::new("two\nlines"),
        ),
        (
            Given::Text("https://example.org/a".into()),
            DroppedText::new("https://example.org/a"),
        ),
        (Given::Link("https://example.org/a".into()), link.clone()),
        (Given::Link("file:///a.txt".into()), file),
        (uris(&["https://example.org/a"]), link),
    ];
    let mut translator = EventTranslator::new();
    let mut hear = |event| translator.window_event(&event, 1.0);
    let position = Point { x: 3.0, y: 4.0 };
    for (content, text) in cases {
        hear(drag_entered(Some((3.0, 4.0))));
        let hovers = [InputEvent::TextHovered { position }];
        assert_eq!(hear(given(content)), hovers);
        let drops = [InputEvent::TextDropped { text, position }];
        assert_eq!(hear(dropped()), drops);
    }
}

#[test]
fn a_text_over_the_limit_of_a_paste_is_not_dropped() {
    let mut translator = EventTranslator::new();
    let mut hear = |event| translator.window_event(&event, 1.0);
    for text in [String::new(), "a".repeat(READ_LIMIT + 1)] {
        hear(drag_entered(Some((3.0, 4.0))));
        assert_eq!(hear(given(Given::Text(text))), []);
        assert_eq!(hear(dropped()), [InputEvent::FileHoverCancelled]);
    }
}

#[test]
fn files_that_arrive_after_the_drop_are_dropped_then() {
    let (uri, file) = a_file();
    let mut translator = EventTranslator::new();
    let mut hear = |event| translator.window_event(&event, 1.0);
    hear(drag_entered(Some((3.0, 4.0))));
    assert_eq!(hear(dropped()), []);
    let dropped_files = InputEvent::FileDropped {
        files: vec![file],
        position: Point { x: 3.0, y: 4.0 },
    };
    assert_eq!(hear(given(uris(&[uri]))), [dropped_files]);
}

#[test]
fn a_drag_that_leaves_or_has_no_file_ends_the_hover() {
    let mut translator = EventTranslator::new();
    let mut hear = |event| translator.window_event(&event, 1.0);
    hear(drag_entered(Some((3.0, 4.0))));
    let other = DataTransferId::from_raw(8);
    assert_eq!(
        hear(WindowEvent::DragLeft { id: other }),
        [],
        "that is another drag"
    );
    assert_eq!(
        hear(WindowEvent::DragLeft { id: DRAG }),
        [InputEvent::FileHoverCancelled]
    );
    assert_eq!(hear(dragged_to(DRAG, (5.0, 5.0))), []);

    hear(drag_entered(Some((3.0, 4.0))));
    hear(given(uris(&["no link"])));
    assert_eq!(hear(dropped()), [InputEvent::FileHoverCancelled]);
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
fn touch(id: usize, phase: TouchPhase, x: f64) -> WindowEvent {
    let finger_id = FingerId::from_raw(id);
    let position = PhysicalPosition::new(x, 40.0);
    let force = Some(Force::Normalized(0.5));
    match phase {
        TouchPhase::Moved => WindowEvent::PointerMoved {
            device_id: None,
            position,
            primary: true,
            source: PointerSource::Touch { finger_id, force },
        },
        TouchPhase::Cancelled => WindowEvent::PointerLeft {
            device_id: None,
            position: Some(position),
            primary: true,
            kind: From::Touch(finger_id),
        },
        _ => WindowEvent::PointerButton {
            device_id: None,
            state: match phase {
                TouchPhase::Started => ElementState::Pressed,
                _ => ElementState::Released,
            },
            position,
            primary: true,
            button: ButtonSource::Touch { finger_id, force },
            is_macos_activation_click: false,
        },
    }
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
    for phase in [TouchPhase::Cancelled, TouchPhase::Moved] {
        assert_eq!(translator.translate(&touch(0, phase, 30.0), 2.0), None);
    }
}

#[test]
fn a_pen_tells_its_pressure_and_tilt_and_gets_a_new_id_once_it_left() {
    let data = TabletToolData {
        force: Some(Force::Normalized(0.25)),
        tilt: Some(TabletToolTilt { x: 30, y: -10 }),
        ..TabletToolData::default()
    };
    let button = |kind, button| ButtonSource::TabletTool {
        kind,
        button,
        data: data.clone(),
    };
    let position = Point { x: 10.0, y: 20.0 };
    let mut translator = EventTranslator::new();
    let mut hear = |event| translator.translate(&event, 2.0);
    let pen = Pointer::pen(PointerId(1))
        .with_pressure(0.25)
        .with_tilt(30.0, -10.0);
    for (which, expected) in [
        (TabletToolButton::Contact, PointerButton::Primary),
        (TabletToolButton::Barrel, PointerButton::Secondary),
    ] {
        let down = pressed(button(TabletToolKind::Pen, which), 20.0, 40.0);
        assert_eq!(
            hear(down),
            Some(InputEvent::PointerDown {
                position,
                button: expected,
                pointer: pen
            })
        );
    }
    let left = WindowEvent::PointerLeft {
        device_id: None,
        position: None,
        primary: true,
        kind: From::TabletTool(TabletToolKind::Pen),
    };
    assert_eq!(
        hear(left),
        Some(InputEvent::PointerLeft {
            pointer: Pointer::pen(PointerId(1))
        })
    );
    let turned = pressed(
        button(TabletToolKind::Eraser, TabletToolButton::Contact),
        20.0,
        40.0,
    );
    let Some(InputEvent::PointerDown { pointer, .. }) = hear(turned) else {
        panic!("the eraser comes down");
    };
    assert_eq!(
        (pointer.id, pointer.kind),
        (PointerId(2), PointerKind::Eraser)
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
        device_id: None,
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
        device_id: None,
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
    let cursor = |x| cursor(x, 40.0);
    let pressed = pressed(MouseButton::Left.into(), 60.0, 40.0);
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
