//! Pastes whose text comes from a program that takes its time.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::channel::UiSender;
use smudge_core::clipboard::{Clipboard, Reading};
use smudge_core::element::show;
use smudge_core::input::{ClipboardAction, InputEvent, Key, Modifiers};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, text_input};

/// What a program answers to a paste once it is ready.
type Answer = UiSender<Option<String>>;

/// A clipboard whose texts come when the test sends them, except for a text of the
/// app itself, which is there at once.
#[derive(Clone, Default)]
struct Slow {
    asked: Rc<RefCell<Vec<Answer>>>,
    own: Rc<RefCell<Option<String>>>,
}

impl Clipboard for Slow {
    fn get(&mut self) -> Option<String> {
        panic!("the field waits for the program");
    }

    fn read(&mut self) -> Reading {
        if let Some(own) = self.own.borrow().clone() {
            return Reading::Done(Some(own));
        }
        let asked = Rc::clone(&self.asked);
        Reading::Waits(Box::new(move |answer| asked.borrow_mut().push(answer)))
    }

    fn set(&mut self, text: String) {
        self.own.replace(Some(text));
    }
}

/// Shows a focused field with `text` while `shown`, which is off while `off`.
fn field(text: &str) -> (Harness, Slow, RwSignal<String>, [RwSignal<bool>; 2]) {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from(text));
    let [shown, off] = [RwSignal::new(true), RwSignal::new(false)];
    let mut harness = Harness::new(240.0, 60.0, 1.0, {
        let (value, shown, off) = (value.clone(), shown.clone(), off.clone());
        move || {
            panel().child(show(
                move || shown.get(),
                move || {
                    let off = off.clone();
                    text_input(value.clone())
                        .width(px(200.0))
                        .disabled(move || off.get())
                        .autofocus()
                },
            ))
        }
    });
    let clipboard = Slow::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    (harness, clipboard, value, [shown, off])
}

/// Asks for the text of the clipboard as the key of a paste does.
fn paste(harness: &mut Harness) {
    harness.event(InputEvent::Clipboard(ClipboardAction::Paste));
    harness.frame();
}

/// Sends `text` for the paste numbered `at`, and returns whether the field still
/// waited for it.
fn answer(harness: &mut Harness, clipboard: &Slow, at: usize, text: Option<&str>) -> bool {
    let answer = clipboard.asked.borrow()[at].clone();
    let taken = answer.send(text.map(String::from)).is_ok();
    harness.frame();
    taken
}

#[test]
fn a_late_text_replaces_the_selection_of_that_time_as_one_step() {
    let (mut harness, clipboard, value, _) = field("ab");
    paste(&mut harness);
    harness.type_text("cd");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::ArrowLeft, shift);
    harness.frame();
    assert_eq!(value.get(), "abcd", "the field works meanwhile");
    assert!(answer(&mut harness, &clipboard, 0, Some("late")));
    assert_eq!(value.get(), "abclate");
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character("z".into()), control);
    harness.frame();
    assert_eq!(value.get(), "abcd");
}

#[test]
fn texts_go_in_as_they_were_asked_for() {
    let (mut harness, clipboard, value, _) = field("");
    for _ in 0..3 {
        paste(&mut harness);
    }
    clipboard.own.replace(Some(String::from("4")));
    paste(&mut harness);
    answer(&mut harness, &clipboard, 2, Some("3"));
    assert_eq!(value.get(), "", "the first one is on its way");
    answer(&mut harness, &clipboard, 0, Some("1"));
    assert_eq!(value.get(), "1");
    answer(&mut harness, &clipboard, 1, None);
    assert_eq!(value.get(), "134", "one without a text holds none up");
}

#[test]
fn a_field_that_was_switched_off_takes_no_late_text() {
    let (mut harness, clipboard, value, [_, off]) = field("ab");
    paste(&mut harness);
    off.set(true);
    harness.frame();
    off.set(false);
    harness.frame();
    answer(&mut harness, &clipboard, 0, Some("late"));
    assert_eq!(value.get(), "ab");
}

#[test]
fn a_field_that_is_gone_takes_no_late_text() {
    let (mut harness, clipboard, value, [shown, _]) = field("ab");
    paste(&mut harness);
    shown.set(false);
    harness.frame();
    assert!(!answer(&mut harness, &clipboard, 0, Some("late")));
    assert_eq!(value.get(), "ab");
}
