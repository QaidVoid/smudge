//! Behavior tests for fields that take only so many characters.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::editor::EditorEdit;
use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::Point;
use smudge_core::input::{ClipboardAction, InputEvent, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{
    TextAreaExt, TextDocument, TextInputExt, TextSystem, text_area, text_area_document, text_input,
};

/// A picture of three characters that a person sees as one.
const ROCKET: &str = "👩\u{200D}🚀";

/// A focused field with the caret at the end of its text.
struct Field {
    harness: Harness,
    value: RwSignal<String>,
    clipboard: MemoryClipboard,
}

fn shortcut(shift: bool) -> Modifiers {
    Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        shift,
        ..Modifiers::default()
    }
}

impl Field {
    fn new(text: &str, build: impl FnOnce(RwSignal<String>) -> AnyElement) -> Field {
        TextSystem::bundled_only().install();
        let value = RwSignal::new(String::from(text));
        let bound = value.clone();
        let mut harness = Harness::new(200.0, 100.0, 1.0, move || panel().child(build(bound)));
        let clipboard = MemoryClipboard::default();
        harness.app().set_clipboard(Box::new(clipboard.clone()));
        harness.frame();
        harness.click(Point { x: 5.0, y: 5.0 });
        harness.press_key_with(Key::End, shortcut(false));
        harness.frame();
        Field {
            harness,
            value,
            clipboard,
        }
    }

    fn input(text: &str, most: usize) -> Field {
        Field::new(text, |value| {
            let field = text_input(value).max_length(most);
            field.width(px(180.0)).height(px(20.0)).into_any()
        })
    }

    fn area(text: &str, most: usize) -> Field {
        Field::new(text, |value| {
            let field = text_area(value).max_length(most);
            field.width(px(180.0)).height(px(60.0)).into_any()
        })
    }

    fn paste(&mut self, text: &str) {
        self.clipboard.set(text.into());
        let paste = InputEvent::Clipboard(ClipboardAction::Paste);
        self.harness.event(paste);
    }

    fn undo(&mut self, redo: bool) {
        let key = Key::Character("z".into());
        self.harness.press_key_with(key, shortcut(redo));
    }

    fn text(&self) -> String {
        self.value.get()
    }
}

#[test]
fn typing_past_the_longest_text_changes_nothing() {
    for mut field in [Field::input("", 3), Field::area("", 3)] {
        field.harness.type_text("abcd");
        field.harness.press_key(Key::Space);
        field.harness.press_key(Key::Enter);
        assert_eq!(field.text(), "abc");
        field.harness.press_key(Key::ArrowLeft);
        field.harness.type_text("x");
        assert_eq!(field.text(), "abc");
        field.harness.press_key(Key::Backspace);
        field.harness.type_text("x");
        assert_eq!(field.text(), "axc", "the caret stayed before the c");
    }
}

#[test]
fn a_refused_letter_is_no_step_to_undo() {
    let mut field = Field::input("", 3);
    field.harness.type_text("abcdef");
    field.undo(false);
    assert_eq!(field.text(), "");
    field.undo(true);
    assert_eq!(field.text(), "abc");
}

#[test]
fn a_paste_brings_what_still_fits() {
    for mut field in [Field::input("ab", 5), Field::area("ab", 5)] {
        field.paste("12345");
        assert_eq!(field.text(), "ab123");
        field.harness.press_key(Key::Backspace);
        assert_eq!(field.text(), "ab12", "the caret is behind the paste");
        field.undo(false);
        field.undo(false);
        assert_eq!(field.text(), "ab");
        field.harness.press_key_with(Key::ArrowLeft, shift());
        field.paste("12345");
        assert_eq!(field.text(), "a1234", "the selection made room");
    }
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

#[test]
fn a_picture_comes_whole_or_not_at_all() {
    let mut field = Field::input("ab", 4);
    field.paste(&format!("{ROCKET}c"));
    assert_eq!(field.text(), "ab");
    field.paste(&format!("c{ROCKET}"));
    assert_eq!(field.text(), "abc");

    let mut field = Field::input("a", 4);
    field.paste(&format!("{ROCKET}c"));
    assert_eq!(field.text(), format!("a{ROCKET}"));

    let mut field = Field::input("", 2);
    field.paste("xe\u{301}");
    assert_eq!(field.text(), "x", "an accent does not lose its letter");
}

#[test]
fn a_preedit_goes_beyond_and_its_word_is_cut() {
    let mut field = Field::input("ab", 4);
    field.harness.event(InputEvent::ImePreedit {
        text: "nihon".into(),
        cursor: None,
    });
    assert_eq!(field.text(), "ab");
    let commit = InputEvent::ImeCommit {
        text: "日本語".into(),
    };
    field.harness.event(commit);
    assert_eq!(field.text(), "ab日本");
}

#[test]
fn a_keyboard_that_composes_in_the_text_is_cut_at_once() {
    let mut field = Field::input("ab", 4);
    let app = field.harness.app();
    let key = app.editor_key(app.root_surface()).expect("it has focus");
    let mut edit = EditorEdit::default();
    edit.replace.push((2..2, "cdef".into()));
    edit.selection = (6, 6);
    edit.composing = Some(2..6);
    field.harness.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(field.text(), "abcd");
    let app = field.harness.app();
    let key = app.editor_key(app.root_surface()).expect("it has focus");
    let span = app.focused_editor(key).expect("the key is new").span();
    assert_eq!(span.selection(), (4, 4));
    assert_eq!(span.composing(), None, "what was cut is finished");
    let mut edit = span.edit();
    edit.replace.push((3..4, "x".into()));
    edit.composing = Some(3..4);
    field.harness.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(field.text(), "abcx");
    let app = field.harness.app();
    let key = app.editor_key(app.root_surface()).expect("it has focus");
    let span = app.focused_editor(key).expect("the key is new").span();
    assert_eq!(span.composing(), Some(3..4), "a word that fits is composed");
}

#[test]
fn an_edit_of_a_keyboard_shares_the_room_among_its_places() {
    let mut field = Field::input("abxy", 7);
    let app = field.harness.app();
    let key = app.editor_key(app.root_surface()).expect("it has focus");
    let mut edit = EditorEdit::default();
    edit.replace.push((0..1, "12".into()));
    edit.replace.push((2..2, "cdef".into()));
    edit.selection = (6, 6);
    field.harness.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(field.text(), "12bcdxy");
    let app = field.harness.app();
    let key = app.editor_key(app.root_surface()).expect("it has focus");
    let span = app.focused_editor(key).expect("the key is new").span();
    assert_eq!(span.selection(), (5, 5), "the caret is behind what fits");
}

#[test]
fn a_refused_letter_leaves_the_caret_on_its_line() {
    let mut field = Field::new("aaaaaaaaaaaaaaaaaaaa bbbbbbbbbb", |value| {
        let field = text_area(value).max_length(5);
        field.width(px(180.0)).height(px(60.0)).into_any()
    });
    field.harness.press_key(Key::Home);
    let place = |field: &mut Field| {
        let app = field.harness.app();
        let key = app.editor_key(app.root_surface()).expect("it has focus");
        let view = app.focused_editor(key).expect("the key is new");
        (view.caret(), view.caret_rect(view.caret()))
    };
    let before = place(&mut field);
    assert_eq!(before.0.byte, 21, "the second line starts at the word");
    field.harness.type_text("x");
    assert_eq!(place(&mut field), before);
}

#[test]
fn text_of_the_app_stays_whole_and_a_person_only_shortens_it() {
    let mut field = Field::input("abcdef", 4);
    assert_eq!(field.text(), "abcdef");
    field.harness.type_text("x");
    field.paste("x");
    assert_eq!(field.text(), "abcdef");
    field.harness.press_key(Key::Backspace);
    assert_eq!(field.text(), "abcde");
    field.undo(false);
    assert_eq!(field.text(), "abcde", "undo leads to nothing too long");
    field.value.set("ghijkl".into());
    field.harness.frame();
    assert_eq!(field.text(), "ghijkl");
    field.harness.press_key_with(Key::ArrowLeft, shift());
    field.paste("x");
    assert_eq!(field.text(), "ghijk", "one for one is too long as well");
    for _ in 0..2 {
        field.harness.press_key(Key::Backspace);
    }
    field.harness.type_text("xy");
    assert_eq!(field.text(), "ghix");
}

#[test]
fn the_longest_text_can_change_while_the_field_shows() {
    let most = RwSignal::new(3);
    let bound = most.clone();
    let mut field = Field::new("", |value| {
        let field = text_input(value).max_length(move || bound.get());
        field.width(px(180.0)).height(px(20.0)).into_any()
    });
    field.harness.type_text("abcde");
    assert_eq!(field.text(), "abc");
    most.set(5);
    field.harness.frame();
    field.harness.type_text("de");
    assert_eq!(field.text(), "abcde");
    most.set(2);
    field.harness.frame();
    assert_eq!(field.text(), "abcde", "a smaller one cuts nothing");
    field.harness.press_key(Key::Backspace);
    field.undo(false);
    assert_eq!(field.text(), "abcd");
}

#[test]
fn a_screen_reader_brings_what_fits() {
    let mut field = Field::input("ab", 4);
    let app = field.harness.app();
    let id = app.focused().expect("the field has the focus");
    assert!(app.set_text_value(id, "123456"));
    assert_eq!(field.text(), "1234");
    let app = field.harness.app();
    assert!(app.replace_selected_text(id, "5"));
    assert_eq!(field.text(), "1234");
}

#[test]
fn a_hidden_password_counts_its_characters_and_not_its_bullets() {
    let mut field = Field::new("", |value| {
        let field = text_input(value).password(true).max_length(4);
        field.width(px(180.0)).height(px(20.0)).into_any()
    });
    field.paste(&format!("{ROCKET}ab"));
    assert_eq!(field.text(), format!("{ROCKET}a"));
    field.harness.press_key_with(Key::ArrowLeft, shift());
    field.harness.press_key_with(Key::ArrowLeft, shift());
    field.paste("12345");
    assert_eq!(field.text(), "1234");
}

#[test]
fn a_document_takes_no_more_either() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(TextDocument::from("one\n"));
    let bound = value.clone();
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        panel().child(
            text_area_document(bound)
                .max_length(6)
                .width(px(180.0))
                .height(px(60.0)),
        )
    });
    harness.frame();
    harness.click(Point { x: 5.0, y: 5.0 });
    harness.press_key_with(Key::End, shortcut(false));
    harness.type_text("two");
    assert_eq!(value.get().to_string(), "one\ntw");
}
