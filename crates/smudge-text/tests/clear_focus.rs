//! Giving the keyboard focus up from a text area's key handler.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::element::clear_focus;
use smudge_core::input::{Handled, InputEvent, Key};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextAreaExt, TextSystem, text_area};

fn paints_preedit_underline(harness: &mut Harness) -> bool {
    harness.settle();
    let output = harness.app().frame();
    output.list.items().iter().any(|item| {
        matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. })
            if rect.height() <= 2.0 && rect.width() > 4.0)
    })
}

fn paints_caret(harness: &mut Harness) -> bool {
    harness.settle();
    let output = harness.app().frame();
    output.list.items().iter().any(|item| {
        matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. }) if rect.width() == 1.0)
    })
}

#[test]
fn clearing_the_focus_sends_the_next_key_to_the_root_and_hides_the_caret() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("draft"));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let root = Rc::clone(&heard);
    let area_value = value.clone();
    let mut harness = Harness::new(240.0, 120.0, 1.0, move || {
        let root = Rc::clone(&root);
        panel()
            .on_key(move |event| {
                if event.pressed {
                    root.borrow_mut().push(event.key.clone());
                }
                Handled::No
            })
            .child(
                text_area(area_value.clone())
                    .width(px(240.0))
                    .height(px(100.0))
                    .autofocus()
                    .on_key_first(|event| {
                        if event.pressed && event.key == Key::Escape {
                            clear_focus();
                            return Handled::Yes;
                        }
                        Handled::No
                    }),
            )
    });
    harness.frame();
    assert!(paints_caret(&mut harness));

    harness.press_key(Key::Escape);
    harness.settle();
    assert_eq!(harness.app().focused(), None);
    assert!(
        !paints_caret(&mut harness),
        "the blurred area hides its caret"
    );

    harness.type_text("x");
    assert_eq!(value.get(), "draft");
    assert_eq!(heard.borrow().len(), 1);
    assert!(matches!(&heard.borrow()[0], Key::Character(text) if text == "x"));
}

#[test]
fn clearing_the_focus_cancels_a_composition_without_committing_it() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("draft"));
    let area_value = value.clone();
    let mut harness = Harness::new(240.0, 120.0, 1.0, move || {
        panel().child(
            text_area(area_value.clone())
                .width(px(240.0))
                .height(px(100.0))
                .autofocus(),
        )
    });
    harness.frame();
    harness.event(InputEvent::ImePreedit {
        text: String::from("こんに"),
        cursor: Some((9, 9)),
    });
    assert!(
        paints_preedit_underline(&mut harness),
        "the composition shows"
    );

    harness.app().clear_focus();
    assert_eq!(harness.app().focused(), None);
    assert!(
        !paints_preedit_underline(&mut harness),
        "the composition is cancelled"
    );
    assert_eq!(value.get(), "draft", "nothing was committed");
}
