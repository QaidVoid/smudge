//! What a middle click pastes, and what sets it.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::Element;
use smudge_core::geometry::Point;
use smudge_core::input::{Handled, InputEvent, Key, KeyEvent, Modifiers, PointerButton};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{
    SelectableExt, TextInput, TextInputExt, TextSystem, label, selection_scope, text_input,
};

/// A clipboard of a system that keeps what was selected last, if it has a
/// `selection`.
#[derive(Default)]
struct System {
    copied: MemoryClipboard,
    selection: Option<MemoryClipboard>,
}

impl Clipboard for System {
    fn get(&mut self) -> Option<String> {
        self.copied.get()
    }

    fn set(&mut self, text: String) {
        self.copied.set(text);
    }

    fn selection(&mut self) -> Option<&mut dyn Clipboard> {
        let selection = self.selection.as_mut()?;
        Some(selection)
    }
}

/// Shows a field with "one two" at the top, an empty one, a password that shows and
/// a text that can only be read, each 30 high, inside a panel that counts its
/// middle clicks. Returns the values of the fields and the count.
fn form() -> (
    Harness,
    MemoryClipboard,
    [RwSignal<String>; 3],
    Rc<RefCell<u32>>,
) {
    TextSystem::bundled_only().install();
    let values = ["one two", "", "secret"].map(|text| RwSignal::new(String::from(text)));
    let clicks = Rc::new(RefCell::new(0));
    let (fields, heard) = (values.clone(), Rc::clone(&clicks));
    let mut harness = Harness::new(240.0, 120.0, 1.0, move || {
        let [first, second, secret] = fields.clone();
        let sized = |field: Element<TextInput>| field.width(px(200.0)).height(px(30.0));
        let heard = Rc::clone(&heard);
        panel()
            .column()
            .on_button_down(move |event| {
                *heard.borrow_mut() += u32::from(event.button == PointerButton::Middle);
                Handled::No
            })
            .child(sized(text_input(first)))
            .child(sized(text_input(second)))
            .child(sized(text_input(secret).password(false)))
            .child(selection_scope(
                || Rc::from([()]),
                |()| String::from("read me"),
                || label("read me").selectable(()).height(px(30.0)),
            ))
    });
    let selection = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(System {
        copied: MemoryClipboard::default(),
        selection: Some(selection.clone()),
    }));
    harness.frame();
    (harness, selection, values, clicks)
}

/// Returns the point at `x` and `y`.
fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Presses and releases `button` at `x` and `y`.
fn press(harness: &mut Harness, button: PointerButton, x: f32, y: f32) {
    harness.move_to(at(x, y));
    harness.event(InputEvent::pointer_down(at(x, y), button));
    harness.event(InputEvent::pointer_up(at(x, y), button));
    harness.frame();
}

/// Holds the button from the left end of the text at `y` to its right end.
fn drag_over(harness: &mut Harness, y: f32) {
    harness.move_to(at(1.0, y));
    harness.button_down(at(1.0, y));
    for x in [20.0, 100.0, 190.0] {
        harness.move_to(at(x, y));
        harness.frame();
    }
}

#[test]
fn a_drag_sets_the_selection_when_it_ends() {
    let (mut harness, mut selection, _, _) = form();
    drag_over(&mut harness, 15.0);
    assert_eq!(selection.get(), None, "it is not finished");
    harness.button_up(at(190.0, 15.0));
    assert_eq!(selection.get().as_deref(), Some("one two"));
    press(&mut harness, PointerButton::Primary, 100.0, 45.0);
    assert_eq!(
        selection.get().as_deref(),
        Some("one two"),
        "nothing is selected"
    );
}

#[test]
fn keys_set_the_selection_when_they_come_up() {
    let (mut harness, mut selection, _, _) = form();
    press(&mut harness, PointerButton::Primary, 190.0, 15.0);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let key = |pressed| {
        InputEvent::Key(KeyEvent {
            key: Key::ArrowLeft,
            pressed,
            repeat: false,
            modifiers: shift,
            text: None,
        })
    };
    for _ in 0..3 {
        harness.event(key(true));
    }
    assert_eq!(selection.get(), None, "the key is held");
    harness.event(key(false));
    assert_eq!(selection.get().as_deref(), Some("two"));
    selection.set(String::from("of another program"));
    harness.press_key(Key::Other);
    assert_eq!(selection.get().as_deref(), Some("of another program"));
}

#[test]
fn a_text_that_can_only_be_read_sets_the_selection() {
    let (mut harness, mut selection, _, _) = form();
    drag_over(&mut harness, 100.0);
    assert_eq!(selection.get(), None, "it is not finished");
    harness.button_up(at(190.0, 100.0));
    assert_eq!(selection.get().as_deref(), Some("read me"));
}

#[test]
fn a_password_sets_no_selection_and_takes_a_paste() {
    let (mut harness, mut selection, [_, _, secret], _) = form();
    drag_over(&mut harness, 75.0);
    harness.button_up(at(190.0, 75.0));
    assert_eq!(selection.get(), None);
    selection.set(String::from(" word"));
    press(&mut harness, PointerButton::Middle, 190.0, 75.0);
    assert_eq!(secret.get(), "secret word");
}

#[test]
fn a_middle_click_pastes_where_the_pointer_is_and_takes_the_focus() {
    let (mut harness, mut selection, [first, ..], clicks) = form();
    selection.set(String::from("more "));
    press(&mut harness, PointerButton::Primary, 100.0, 45.0);
    press(&mut harness, PointerButton::Secondary, 1.0, 15.0);
    assert_eq!(first.get(), "one two");
    press(&mut harness, PointerButton::Middle, 1.0, 15.0);
    assert_eq!(first.get(), "more one two");
    assert_eq!(*clicks.borrow(), 0, "the field took the click");
    harness.frame();
    harness.type_text("x");
    harness.frame();
    assert_eq!(first.get(), "more xone two");
}

#[test]
fn a_middle_click_does_nothing_without_a_selection_of_the_system() {
    let (mut harness, _, [first, ..], clicks) = form();
    harness.app().set_clipboard(Box::new(System {
        copied: MemoryClipboard::default(),
        selection: None,
    }));
    press(&mut harness, PointerButton::Primary, 190.0, 15.0);
    press(&mut harness, PointerButton::Middle, 1.0, 15.0);
    harness.type_text("x");
    harness.frame();
    assert_eq!(first.get(), "one twox", "the caret stays");
    assert_eq!(*clicks.borrow(), 1, "the panel around the field hears it");
}

#[test]
fn a_middle_click_belongs_to_a_handler_of_the_field() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("one"));
    let field = value.clone();
    let mut harness = Harness::new(240.0, 60.0, 1.0, move || {
        text_input(field.clone())
            .width(px(200.0))
            .on_button_down(|_| Handled::Yes)
    });
    let mut selection = MemoryClipboard::default();
    selection.set(String::from("more"));
    harness.app().set_clipboard(Box::new(System {
        copied: MemoryClipboard::default(),
        selection: Some(selection),
    }));
    harness.frame();
    press(&mut harness, PointerButton::Middle, 10.0, 10.0);
    assert_eq!(value.get(), "one");
}
