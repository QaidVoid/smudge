//! Headless tests for keys offered to an application before field editing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::input::{Handled, InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;

use crate::{TextAlign, TextInputExt, TextSystem, text_input};

#[test]
fn plain_enter_is_intercepted_and_shift_enter_keeps_normal_handling() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let calls = Rc::new(Cell::new(0));
    let bubbled = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        let mut sends = 0;
        panel()
            .on_key(move |event| {
                if event.pressed && event.key == Key::Enter {
                    parent.set(parent.get() + 1);
                }
                Handled::No
            })
            .child(
                text_input(value.clone())
                    .width(px(240.0))
                    .height(px(100.0))
                    .autofocus()
                    .on_key_first(move |event| {
                        if event.pressed && event.key == Key::Enter && !event.modifiers.shift {
                            sends += 1;
                            counted.set(sends);
                            Handled::Yes
                        } else {
                            Handled::No
                        }
                    }),
            )
    });
    harness.frame();
    harness.type_text("draft");

    harness.press_key(Key::Enter);
    assert_eq!(value.get(), "draft");
    assert_eq!(calls.get(), 1);
    assert_eq!(bubbled.get(), 0);

    harness.press_key_with(
        Key::Enter,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.type_text("next");
    assert_eq!(value.get(), "draftnext");
    assert_eq!(calls.get(), 1);
    assert_eq!(bubbled.get(), 1);
}

#[test]
fn intercepted_down_and_backspace_preserve_text_and_caret() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let calls = Rc::new(Cell::new(0));
    let bubbled = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        panel()
            .on_key(move |event| {
                if event.pressed && matches!(event.key, Key::ArrowDown | Key::Backspace) {
                    parent.set(parent.get() + 1);
                }
                Handled::No
            })
            .child(
                text_input(value.clone())
                    .width(px(240.0))
                    .height(px(100.0))
                    .autofocus()
                    .on_key_first(move |event| {
                        if event.pressed && matches!(event.key, Key::ArrowDown | Key::Backspace) {
                            counted.set(counted.get() + 1);
                            Handled::Yes
                        } else {
                            Handled::No
                        }
                    }),
            )
    });
    harness.frame();
    harness.type_text("abcd");
    harness.press_key(Key::ArrowLeft);
    harness.press_key(Key::ArrowLeft);
    harness.press_key(Key::ArrowDown);
    harness.press_key(Key::Backspace);
    assert_eq!(value.get(), "abcd");
    harness.type_text("X");

    assert_eq!(value.get(), "abXcd");
    assert_eq!(calls.get(), 2);
    assert_eq!(bubbled.get(), 0);
}

#[test]
fn declining_a_key_preserves_typing_and_unhandled_bubbling() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let bubbled = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&seen);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        panel()
            .on_key(move |event| {
                if event.pressed {
                    parent.borrow_mut().push(event.key.clone());
                }
                Handled::No
            })
            .child(
                text_input(value.clone())
                    .autofocus()
                    .on_key_first(move |event| {
                        if event.pressed {
                            recorded.borrow_mut().push(event.key.clone());
                        }
                        Handled::No
                    }),
            )
    });
    harness.frame();
    harness.type_text("ab");
    harness.press_key(Key::ArrowLeft);
    harness.type_text("X");
    harness.press_key(Key::Escape);

    assert_eq!(value.get(), "aXb");
    assert_eq!(
        *seen.borrow(),
        vec![
            Key::Character(String::from("a")),
            Key::Character(String::from("b")),
            Key::ArrowLeft,
            Key::Character(String::from("X")),
            Key::Escape,
        ]
    );
    assert_eq!(*bubbled.borrow(), vec![Key::Escape]);
}

#[test]
fn composition_skips_the_hook_and_commit_restores_it() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("ab"));
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_input(value.clone())
            .autofocus()
            .on_key_first(move |_event| {
                counted.set(counted.get() + 1);
                Handled::Yes
            })
    });
    harness.frame();
    harness.event(InputEvent::ImePreedit {
        text: String::from("候"),
        cursor: Some((3, 3)),
    });
    harness.frame();
    assert_eq!(value.get(), "ab");

    let enter = KeyEvent {
        key: Key::Enter,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    };
    harness.event(InputEvent::Key(KeyEvent {
        pressed: false,
        ..enter.clone()
    }));
    assert_eq!(calls.get(), 0);
    harness.event(InputEvent::Key(enter.clone()));
    assert_eq!(calls.get(), 0);
    harness.event(InputEvent::Key(KeyEvent {
        key: Key::Backspace,
        ..enter.clone()
    }));
    assert_eq!(calls.get(), 0);
    assert_eq!(value.get(), "a");

    harness.event(InputEvent::ImePreedit {
        text: String::new(),
        cursor: None,
    });
    harness.event(InputEvent::ImeCommit {
        text: String::from("候"),
    });
    harness.frame();
    let committed = value.get();
    assert_eq!(committed, "a候");
    harness.event(InputEvent::Key(enter));
    assert_eq!(calls.get(), 1);
    assert_eq!(value.get(), committed);
}

#[test]
fn releases_and_repeats_reach_the_hook_before_default_handling() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let bubbled = Rc::new(Cell::new(0));
    let recorded = Rc::clone(&seen);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        panel()
            .on_key(move |_event| {
                parent.set(parent.get() + 1);
                Handled::No
            })
            .child(
                text_input(value.clone())
                    .autofocus()
                    .on_key_first(move |event| {
                        recorded.borrow_mut().push(event.clone());
                        Handled::Yes
                    }),
            )
    });
    harness.frame();
    let press = KeyEvent {
        key: Key::Enter,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    };
    let events = [
        press.clone(),
        KeyEvent {
            repeat: true,
            ..press.clone()
        },
        KeyEvent {
            pressed: false,
            ..press
        },
    ];
    for event in &events {
        harness.event(InputEvent::Key(event.clone()));
    }
    harness.frame();

    assert_eq!(*seen.borrow(), events);
    assert_eq!(value.get(), "");
    assert_eq!(bubbled.get(), 0);
}

#[test]
fn the_hook_can_read_owner_context_and_write_a_signal() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let calls = RwSignal::new(0_u32);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        provide_context(calls.clone());
        text_input(value.clone()).autofocus().on_key_first(|event| {
            let count = use_context::<RwSignal<u32>>()
                .expect("the field's owner inherits its build context");
            if event.pressed {
                count.update(|count| *count += 1);
            }
            Handled::Yes
        })
    });
    harness.frame();
    harness.press_key(Key::Enter);
    harness.press_key(Key::Enter);

    assert_eq!(calls.get(), 2);
    assert_eq!(value.get(), "");
}

#[test]
fn remount_uses_only_the_newest_callback() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let old_calls = Rc::new(Cell::new(0));
    let new_calls = Rc::new(Cell::new(0));
    let old = Rc::clone(&old_calls);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_input(value.clone())
            .autofocus()
            .on_key_first(move |event| {
                if event.pressed {
                    old.set(old.get() + 1);
                }
                Handled::Yes
            })
    });
    harness.frame();
    harness.press_key(Key::Enter);
    assert_eq!(old_calls.get(), 1);

    let old = Rc::clone(&old_calls);
    let new = Rc::clone(&new_calls);
    harness.app().remount(|| {
        text_input(value.clone())
            .autofocus()
            .on_key_first(move |event| {
                if event.pressed {
                    old.set(old.get() + 1);
                }
                Handled::No
            })
            .on_key_first(move |event| {
                if event.pressed {
                    new.set(new.get() + 1);
                }
                Handled::Yes
            })
    });
    harness.frame();
    harness.press_key(Key::Enter);
    harness.press_key(Key::Enter);

    assert_eq!(old_calls.get(), 1);
    assert_eq!(new_calls.get(), 2);
    assert_eq!(value.get(), "");
}

/// Returns the input's semantics node, the only one showing text here.
fn input_node(harness: &mut Harness) -> smudge_core::semantics::SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::TextInput)
        .expect("the input shows")
}

#[test]
fn a_single_line_input_centers_its_line_in_a_taller_box() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("hi"));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_input(value.clone()).width(px(240.0)).height(px(100.0))
    });
    harness.settle();
    let node = input_node(&mut harness);
    let run = &node.text_runs[0];
    let expected_top = (node.bounds.height() - run.bounds.height()) / 2.0;
    assert!(
        (run.bounds.y0 - expected_top).abs() < 1.0,
        "the line sits at {} in a box {} tall, expected {}",
        run.bounds.y0,
        node.bounds.height(),
        expected_top
    );
    assert!(
        run.bounds.x0.abs() < 3.0,
        "an unaligned line starts at its box's start, got {}",
        run.bounds.x0
    );
}

#[test]
fn text_align_centers_a_line_in_a_field_with_width_to_spare() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("hi"));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_input(value.clone())
            .width(px(240.0))
            .height(px(32.0))
            .text_align(TextAlign::Center)
    });
    harness.settle();
    let node = input_node(&mut harness);
    let run = &node.text_runs[0];
    let expected_left = (node.bounds.width() - run.bounds.width()) / 2.0;
    assert!(
        (run.bounds.x0 - expected_left).abs() < 3.0,
        "the line starts at {} in a box {} wide, expected {}",
        run.bounds.x0,
        node.bounds.width(),
        expected_left
    );
}

#[test]
fn a_click_over_centered_text_places_the_caret_where_it_lands() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("abcd"));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_input(value.clone())
            .width(px(240.0))
            .height(px(32.0))
            .text_align(TextAlign::Center)
    });
    harness.settle();
    let node = input_node(&mut harness);
    let run = node.text_runs[0].clone();
    let top = node.bounds.y0 + run.bounds.y0;

    // The right half of the line's first character, which is nearest to
    // the boundary after it.
    let first = node.bounds.x0 + run.bounds.x0 + run.character_positions[0];
    let near_right = run.character_widths[0] - 1.0;
    harness.click(smudge_core::geometry::Point {
        x: first + near_right,
        y: top + run.bounds.height() / 2.0,
    });
    harness.settle();
    let focus = input_node(&mut harness)
        .text_selection
        .expect("the click focuses the field")
        .focus;
    assert_eq!(focus.byte, 1, "the click lands in the first character");

    // The field's left edge is far from the centered line, so it takes the
    // caret to the start.
    harness.click(smudge_core::geometry::Point {
        x: node.bounds.x0 + 2.0,
        y: top + run.bounds.height() / 2.0,
    });
    harness.settle();
    let focus = input_node(&mut harness)
        .text_selection
        .expect("the click keeps the field focused")
        .focus;
    assert_eq!(focus.byte, 0, "a click before the line reaches its start");
}
