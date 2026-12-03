//! Shortcuts at the root that run before a focused text area.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::input::{Handled, InputEvent, Key, Modifiers};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextAreaExt, TextSystem, text_area};

#[test]
fn a_root_capture_handler_takes_ctrl_k_before_a_focused_text_area() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("draft"));
    let palette = Rc::new(Cell::new(0u32));
    let area_heard = Rc::new(Cell::new(0u32));
    let mut harness = Harness::new(240.0, 120.0, 1.0, {
        let value = value.clone();
        let palette = Rc::clone(&palette);
        let area_heard = Rc::clone(&area_heard);
        move || {
            let palette = Rc::clone(&palette);
            let area_heard = Rc::clone(&area_heard);
            panel()
                .on_key_capture(move |event| {
                    if event.pressed
                        && event.modifiers.control
                        && event.key == Key::Character("k".into())
                    {
                        palette.set(palette.get() + 1);
                        Handled::Yes
                    } else {
                        Handled::No
                    }
                })
                .child(
                    text_area(value.clone())
                        .width(px(240.0))
                        .height(px(100.0))
                        .autofocus()
                        .on_key_first(move |event| {
                            if event.pressed {
                                area_heard.set(area_heard.get() + 1);
                            }
                            Handled::No
                        }),
                )
        }
    });
    harness.frame();

    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character("k".into()), control);
    harness.frame();
    assert_eq!(palette.get(), 1);
    assert_eq!(area_heard.get(), 0, "the area never hears the shortcut");
    assert_eq!(value.get(), "draft");

    harness.type_text("x");
    harness.frame();
    assert_eq!(palette.get(), 1);
    assert_eq!(value.get(), "draftx", "keys the capture leaves still type");
}

#[test]
fn a_root_escape_capture_waits_while_the_focused_area_composes() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("draft"));
    let escapes = Rc::new(Cell::new(0u32));
    let mut harness = Harness::new(240.0, 120.0, 1.0, {
        let value = value.clone();
        let escapes = Rc::clone(&escapes);
        move || {
            let escapes = Rc::clone(&escapes);
            panel()
                .on_key_capture(move |event| {
                    if event.pressed && event.key == Key::Escape {
                        escapes.set(escapes.get() + 1);
                        Handled::Yes
                    } else {
                        Handled::No
                    }
                })
                .child(
                    text_area(value.clone())
                        .width(px(240.0))
                        .height(px(100.0))
                        .autofocus(),
                )
        }
    });
    harness.frame();

    harness.event(InputEvent::ImePreedit {
        text: "ka".into(),
        cursor: Some((2, 2)),
    });
    harness.frame();
    harness.press_key(Key::Escape);
    harness.press_key(Key::Enter);
    harness.frame();
    assert_eq!(escapes.get(), 0, "the capture never hears a composing key");
    assert_eq!(
        value.get(),
        "draft\n",
        "the field handles the composing keys as it does without a capture"
    );

    harness.event(InputEvent::ImePreedit {
        text: String::new(),
        cursor: None,
    });
    harness.frame();
    harness.press_key(Key::Escape);
    assert_eq!(
        escapes.get(),
        1,
        "the capture hears Escape once composing ends"
    );
}
