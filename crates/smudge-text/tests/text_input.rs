//! Text input editing, through the headless harness and the editor directly.
//!
//! The harness tests cover what a user does: typing, deleting, selecting,
//! composing with an input method, and copying, cutting and pasting, plus
//! the pixels a blink damages. A property test drives random keys and
//! outside writes against an editor that applies the same edits directly.
//! The editor-level tests cover the caret in right-to-left text, which is
//! only meaningful in parley's own geometry.

use std::time::Duration;

use proptest::prelude::*;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Color, PixelRect, Point, Rect};
use smudge_core::input::{
    ClipboardAction, Handled, InputEvent, Key, Modifiers, Pointer, PointerButton,
};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::px;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{Editor, PressHold, TextInputExt, TextStyle, text_input};

/// How long the caret stays visible or hidden in one blink, the same period
/// the input uses.
const BLINK: Duration = Duration::from_millis(530);

/// The viewport of a plain input harness, in logical pixels.
const VIEWPORT: (f32, f32) = (200.0, 60.0);

/// Mounts an input bound to a fresh signal, and returns the harness and the
/// signal.
fn mounted(initial: &str) -> (Harness, RwSignal<String>) {
    let value = RwSignal::new(String::from(initial));
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        text_input(bound.clone())
            .width(px(VIEWPORT.0))
            .height(px(VIEWPORT.1))
    });
    harness.frame();
    (harness, value)
}

/// Clicks in the middle of the input, which focuses it, and settles.
fn focus(harness: &mut Harness) {
    harness.click(Point {
        x: 60.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.settle();
}

#[test]
fn typing_then_backspace_leaves_the_rest_of_the_text() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("héllo");
    assert_eq!(value.get(), "héllo", "the signal carries every typed rune");

    harness.press_key(Key::Backspace);
    assert_eq!(value.get(), "héll", "backspace removes one grapheme");
}

#[test]
fn control_backspace_deletes_the_word_before_the_caret() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("hello world");
    let modifiers = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Backspace, modifiers);
    assert_eq!(value.get(), "hello ", "the word goes, the space stays");
}

#[test]
fn shift_home_selects_to_the_start_and_typing_replaces_the_selection() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("hello world");
    harness.press_key_with(
        Key::Home,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.type_text("X");
    assert_eq!(value.get(), "X", "the selection is gone, replaced by X");
}

#[test]
fn command_a_selects_all_and_typing_replaces() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("keep one");
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.type_text("X");
    assert_eq!(value.get(), "X");
}

#[test]
fn undo_removes_typed_text_a_word_at_a_time_and_redo_brings_it_back() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    let z = || Key::Character(String::from("z"));
    let redo = Modifiers {
        shift: true,
        ..command()
    };

    harness.type_text("hello world");
    harness.press_key_with(z(), command());
    assert_eq!(value.get(), "hello", "the last word goes first");
    harness.press_key_with(z(), command());
    assert_eq!(value.get(), "");
    harness.press_key_with(z(), command());
    assert_eq!(value.get(), "", "undo past the first step does nothing");

    harness.press_key_with(z(), redo);
    assert_eq!(value.get(), "hello");
    harness.press_key_with(z(), redo);
    assert_eq!(value.get(), "hello world");

    harness.press_key_with(z(), command());
    harness.type_text("!");
    harness.press_key_with(z(), redo);
    assert_eq!(value.get(), "hello!", "an edit after an undo ends redo");
}

#[test]
fn a_word_delete_is_an_undo_step_of_its_own() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    let z = || Key::Character(String::from("z"));

    harness.type_text("hello world");
    harness.press_key_with(
        Key::Backspace,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    harness.press_key(Key::Backspace);
    assert_eq!(value.get(), "hello");
    harness.press_key_with(z(), command());
    assert_eq!(value.get(), "hello ", "the grapheme delete undoes alone");
    harness.press_key_with(z(), command());
    assert_eq!(value.get(), "hello world", "then the word delete");
}

#[test]
fn committed_text_is_an_undo_step_of_its_own() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.event(InputEvent::ImeCommit {
        text: String::from("世界"),
    });
    harness.type_text("x");
    harness.press_key_with(Key::Character(String::from("z")), command());
    assert_eq!(value.get(), "世界", "the typed character undoes alone");
}

#[test]
fn undo_puts_the_selection_back() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("hello");
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.type_text("X");
    harness.press_key_with(Key::Character(String::from("z")), command());
    assert_eq!(value.get(), "hello");
    harness.type_text("Y");
    assert_eq!(value.get(), "Y", "the whole text was selected again");
}

#[test]
fn an_outside_write_ends_the_undo_history() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("draft");
    value.set(String::from("saved"));
    harness.settle();
    harness.press_key_with(Key::Character(String::from("z")), command());
    assert_eq!(value.get(), "saved", "undo never brings back replaced text");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn control_y_redoes() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("word");
    harness.press_key_with(Key::Character(String::from("z")), command());
    harness.press_key_with(Key::Character(String::from("y")), command());
    assert_eq!(value.get(), "word");
}

/// Returns the modifiers of the platform's command key.
fn command() -> Modifiers {
    #[cfg(target_os = "macos")]
    {
        Modifiers {
            meta: true,
            ..Modifiers::default()
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }
}

#[test]
fn enter_and_tab_do_not_edit_and_tab_wraps_to_the_input() {
    let (mut harness, value) = mounted("text");
    focus(&mut harness);

    harness.press_key(Key::Enter);
    assert_eq!(value.get(), "text", "Enter inserts nothing");

    harness.press_key(Key::Tab);
    assert_eq!(value.get(), "text", "Tab inserts nothing");
    assert!(
        harness.app().focused().is_some(),
        "Tab wraps to the input itself when it is the only focusable node"
    );
}

#[test]
fn an_ime_commit_inserts_without_a_key_event() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.event(InputEvent::ImeCommit {
        text: String::from("世界"),
    });
    assert_eq!(value.get(), "世界", "the committed text is in the signal");
}

/// A fill the height of an underline but wider than a caret, which is what
/// a composing preedit paints beneath its text.
fn is_underline(rect: &Rect) -> bool {
    rect.height() <= 2.0 && rect.width() > 4.0
}

/// Commits `text` in the order the platform sends a commit: an empty
/// preedit clears the composition first, then the commit arrives.
fn ime_commit(harness: &mut Harness, text: &str) {
    harness.event(InputEvent::ImePreedit {
        text: String::new(),
        cursor: None,
    });
    harness.event(InputEvent::ImeCommit {
        text: String::from(text),
    });
}

#[test]
fn a_preedit_draws_underlined_text_and_never_touches_the_signal() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.event(InputEvent::ImePreedit {
        text: String::from("こんに"),
        cursor: Some((9, 9)),
    });
    harness.settle();

    let (fills, runs) = painted(&mut harness);
    assert!(
        !runs.is_empty(),
        "the composing text is drawn before it is committed"
    );
    assert!(
        fills.iter().any(is_underline),
        "the composing text is underlined: {fills:?}"
    );
    assert_eq!(
        value.get(),
        "",
        "the preedit is not committed text, so the signal waits"
    );

    ime_commit(&mut harness, "今日は");
    harness.settle();

    assert_eq!(value.get(), "今日は", "the commit writes the signal");
    let (fills, _) = painted(&mut harness);
    assert!(
        !fills.iter().any(is_underline),
        "the underline goes once the text is committed: {fills:?}"
    );
}

#[test]
fn a_commit_while_composing_takes_the_preedit_place() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.event(InputEvent::ImePreedit {
        text: String::from("こんにちは"),
        cursor: Some((15, 15)),
    });
    harness.event(InputEvent::ImeCommit {
        text: String::from("今日は"),
    });
    harness.settle();

    assert_eq!(
        value.get(),
        "今日は",
        "the committed text replaced the preedit, it did not follow it"
    );
    harness.type_text("x");
    harness.settle();
    assert_eq!(
        value.get(),
        "今日はx",
        "the caret sits after the committed text"
    );
}

#[test]
fn a_canceled_preedit_leaves_the_text_as_it_was() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    harness.type_text("ab");

    harness.event(InputEvent::ImePreedit {
        text: String::from("かんじ"),
        cursor: Some((9, 9)),
    });
    harness.settle();
    harness.event(InputEvent::ImePreedit {
        text: String::new(),
        cursor: None,
    });
    harness.settle();

    assert_eq!(value.get(), "ab", "the cancel is not an edit of the value");
    harness.type_text("c");
    harness.settle();
    assert_eq!(
        value.get(),
        "abc",
        "the caret sits where the preedit was, and typing goes on"
    );
}

/// Sends the commit with no text that ends a composition by itself.
fn empty_commit(harness: &mut Harness) {
    harness.event(InputEvent::ImeCommit {
        text: String::new(),
    });
}

#[test]
fn an_empty_commit_drops_the_composition_and_lets_undo_run() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    harness.type_text("ab");
    harness.settle();
    let before = input_node(&mut harness).text_selection;

    harness.event(InputEvent::ImePreedit {
        text: String::from("ka"),
        cursor: Some((2, 2)),
    });
    harness.settle();
    assert!(painted(&mut harness).0.iter().any(is_underline));

    empty_commit(&mut harness);
    harness.frame();
    assert!(!painted(&mut harness).0.iter().any(is_underline));
    let node = input_node(&mut harness);
    assert_eq!(node.value.as_deref(), Some("ab"));
    assert_eq!(node.text_selection, before);

    empty_commit(&mut harness);
    ime_commit(&mut harness, "");
    harness.press_key_with(Key::Character(String::from("z")), command());
    assert_eq!(value.get(), "", "undo reverses the typing before it");
    ime_commit(&mut harness, "\u{304b}");
    empty_commit(&mut harness);
    assert_eq!(value.get(), "\u{304b}", "a later commit inserts once");
}

#[test]
fn an_empty_commit_drops_the_composition_while_a_hold_claims_the_press() {
    let hold = PressHold::new();
    let (mut harness, value) = held("word", &hold);
    focus(&mut harness);
    harness.press_key(Key::End);
    harness.event(InputEvent::ImePreedit {
        text: String::from("ka"),
        cursor: Some((2, 2)),
    });
    harness.settle();

    hold.claim();
    empty_commit(&mut harness);
    harness.settle();
    assert!(!painted(&mut harness).0.iter().any(is_underline));
    hold.release();
    harness.type_text("X");
    assert_eq!(value.get(), "wordX");
}

#[test]
fn composing_over_a_selection_replaces_it_like_typing() {
    let (mut harness, value) = mounted("hello world");
    focus(&mut harness);
    harness.press_key(Key::Home);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..5 {
        harness.press_key_with(Key::ArrowRight, shift);
    }

    harness.event(InputEvent::ImePreedit {
        text: String::from("こん"),
        cursor: Some((6, 6)),
    });
    harness.settle();
    assert_eq!(
        value.get(),
        " world",
        "the composition takes the selection's place as soon as it starts"
    );

    ime_commit(&mut harness, "今度");
    harness.settle();
    assert_eq!(
        value.get(),
        "今度 world",
        "the committed text stands where the selection was"
    );

    harness.press_key_with(Key::Character(String::from("z")), command());
    assert_eq!(value.get(), " world", "undo removes the commit");
    harness.press_key_with(Key::Character(String::from("z")), command());
    assert_eq!(
        value.get(),
        "hello world",
        "a second undo brings the selection back"
    );
}

#[test]
fn a_paste_while_composing_ends_the_composition() {
    let (mut harness, value, mut clipboard) = mounted_with_clipboard("");
    focus(&mut harness);

    // The input method puts a preedit of two multi-byte characters in and
    // places the caret inside it.
    harness.event(InputEvent::ImePreedit {
        text: String::from("ãé"),
        cursor: Some((4, 1)),
    });
    harness.settle();

    // Pasting over the selected tail of the preedit, with as many bytes as
    // it replaces, would leave a range shifted by bytes ending inside the
    // pasted character if the composition outlived the paste.
    clipboard.set(String::from("xé"));
    harness.press_key_with(Key::Character(String::from("v")), command());
    harness.settle();
    assert_eq!(
        value.get(),
        "xé",
        "the paste drops the preedit and inserts at its start"
    );

    harness.event(InputEvent::ImeCommit {
        text: String::from("あ"),
    });
    harness.settle();
    assert_eq!(
        value.get(),
        "xéあ",
        "the paste cancelled the composition, so the commit lands at the caret"
    );
}

#[test]
fn losing_the_focus_cancels_the_composition() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        panel()
            .column()
            .child(
                text_input(bound.clone())
                    .width(px(VIEWPORT.0))
                    .height(px(30.0)),
            )
            .child(panel().width(px(40.0)).height(px(20.0)).focusable())
    });
    harness.frame();
    let input = Point { x: 60.0, y: 15.0 };
    let other = Point { x: 20.0, y: 45.0 };
    harness.click(input);
    harness.settle();
    harness.type_text("ab");

    harness.event(InputEvent::ImePreedit {
        text: String::from("かんじ"),
        cursor: Some((9, 9)),
    });
    harness.settle();
    let (fills, _) = painted(&mut harness);
    assert!(
        fills.iter().any(is_underline),
        "the composition is showing: {fills:?}"
    );

    harness.click(other);
    harness.settle();
    let (fills, _) = painted(&mut harness);
    assert!(
        !fills.iter().any(is_underline),
        "the preedit goes with the focus: {fills:?}"
    );
    assert_eq!(
        value.get(),
        "ab",
        "a composition that dies with the focus commits nothing"
    );

    // Real clicks take longer than the double click window, which the
    // virtual clock of the harness only crosses when the test advances it.
    harness.advance(Duration::from_secs(1));
    harness.click(input);
    harness.settle();
    harness.type_text("c");
    harness.settle();
    assert_eq!(
        value.get(),
        "abc",
        "typing after the lost composition edits the field, not a stale \
         preedit"
    );
}

/// Mounts an input bound to a fresh signal with a memory clipboard
/// installed, and returns the harness, the signal and a shared handle on
/// the clipboard.
fn mounted_with_clipboard(initial: &str) -> (Harness, RwSignal<String>, MemoryClipboard) {
    let (mut harness, value) = mounted(initial);
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    (harness, value, clipboard)
}

#[test]
fn copy_then_paste_duplicates_the_selection() {
    let (mut harness, value, mut clipboard) = mounted_with_clipboard("");
    focus(&mut harness);

    harness.type_text("hello world");
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.press_key_with(Key::Character(String::from("c")), command());
    assert_eq!(
        clipboard.get().as_deref(),
        Some("hello world"),
        "copy puts the selected text on the clipboard"
    );

    harness.press_key(Key::ArrowRight);
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(
        value.get(),
        "hello worldhello world",
        "paste inserts the copied text at the caret"
    );
}

#[test]
fn cut_moves_the_selection_to_the_clipboard() {
    let (mut harness, value, mut clipboard) = mounted_with_clipboard("");
    focus(&mut harness);

    harness.type_text("hello world");
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.press_key_with(Key::Character(String::from("x")), command());
    assert_eq!(value.get(), "", "cut removes the selected text");
    assert_eq!(
        clipboard.get().as_deref(),
        Some("hello world"),
        "cut puts the selected text on the clipboard"
    );

    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(value.get(), "hello world", "paste brings it back");
}

#[test]
fn clipboard_actions_copy_and_paste_without_key_events() {
    let (mut harness, value, mut clipboard) = mounted_with_clipboard("selected");
    focus(&mut harness);
    harness.press_key_with(Key::Character("a".into()), command());

    harness.event(InputEvent::Clipboard(ClipboardAction::Copy));
    assert_eq!(clipboard.get().as_deref(), Some("selected"));
    assert_eq!(value.get(), "selected");

    clipboard.set("replacement".into());
    harness.event(InputEvent::Clipboard(ClipboardAction::Paste));
    assert_eq!(value.get(), "replacement");
}

#[test]
fn a_rejected_cut_preserves_the_text_and_selection() {
    struct RefusesWrites;

    impl Clipboard for RefusesWrites {
        fn get(&mut self) -> Option<String> {
            None
        }

        fn set(&mut self, _: String) {}

        fn try_set(&mut self, _: String) -> bool {
            false
        }
    }

    let (mut harness, value) = mounted("keep this");
    focus(&mut harness);
    harness.app().set_clipboard(Box::new(RefusesWrites));
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.event(InputEvent::Clipboard(ClipboardAction::Cut));
    assert_eq!(value.get(), "keep this");

    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.event(InputEvent::Clipboard(ClipboardAction::Cut));
    assert_eq!(value.get(), "");
    assert_eq!(clipboard.get().as_deref(), Some("keep this"));
}

#[test]
fn a_paste_flattens_line_breaks_into_spaces() {
    let (mut harness, value, mut clipboard) = mounted_with_clipboard("");
    focus(&mut harness);

    clipboard.set(String::from("one\ntwo\r\nthree"));
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(
        value.get(),
        "one two three",
        "a single line takes a multi-line paste as spaces, a CRLF pair as one"
    );

    clipboard.set(String::from("\r\nx\ry\nz"));
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(
        value.get(),
        "one two three x y z",
        "every kind of line break becomes exactly one space"
    );

    clipboard.set(String::from("\r\n\r"));
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(
        value.get(),
        "one two three x y z  ",
        "a paste of nothing but line breaks becomes spaces"
    );
}

#[test]
fn a_paste_flattens_every_mandatory_break_into_one_space() {
    let (mut harness, value, mut clipboard) = mounted_with_clipboard("");
    focus(&mut harness);

    clipboard.set(String::from("a\u{0B}b\u{0C}c\u{85}d\u{2028}e\u{2029}f"));
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(
        value.get(),
        "a b c d e f",
        "vertical tab, form feed, next line and the line and paragraph separators become spaces"
    );
}

#[test]
fn a_paste_is_an_undo_step_of_its_own() {
    let (mut harness, value, mut clipboard) = mounted_with_clipboard("");
    focus(&mut harness);

    harness.type_text("ab");
    clipboard.set(String::from("c"));
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(value.get(), "abc");

    harness.press_key_with(Key::Character(String::from("z")), command());
    assert_eq!(
        value.get(),
        "ab",
        "undo takes back the paste and not the word typed before it"
    );
}

#[test]
fn without_a_clipboard_the_clipboard_keys_do_nothing() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("kept");
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.press_key_with(Key::Character(String::from("x")), command());
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(
        value.get(),
        "kept",
        "cut and paste without a clipboard change nothing and do not panic"
    );
}

#[test]
fn a_press_at_the_edges_places_the_caret_at_the_matching_end() {
    let (mut harness, value) = mounted("abcdef");
    harness.settle();

    harness.click(Point {
        x: 2.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.settle();
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "Xabcdef",
        "a press near the left edge puts the caret at the start"
    );

    value.set(String::from("abcdef"));
    harness.settle();

    harness.click(Point {
        x: VIEWPORT.0 - 2.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.settle();
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "abcdefX",
        "a press near the right edge puts the caret at the end"
    );
}

#[test]
fn a_drag_selects_and_typing_replaces_the_selection() {
    let (mut harness, value) = mounted("abcdef");
    focus(&mut harness);

    harness.button_down(Point {
        x: 2.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.move_to(Point {
        x: VIEWPORT.0 - 2.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.button_up(Point {
        x: VIEWPORT.0 - 2.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.type_text("X");
    assert_eq!(value.get(), "X", "the drag selected everything");
}

#[test]
fn a_double_click_selects_a_word() {
    let (mut harness, value) = mounted("foo bar");
    focus(&mut harness);

    // Both clicks land inside "bar", which ends the text and so owns the
    // right side of the field.
    let point = Point {
        x: VIEWPORT.0 - 10.0,
        y: VIEWPORT.1 / 2.0,
    };
    harness.click(point);
    harness.click(point);
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "foo X",
        "the double click selected the word under the pointer"
    );
}

#[test]
fn clicks_too_far_apart_in_time_or_space_are_not_a_double_click() {
    let (mut harness, value) = mounted("foo bar");
    focus(&mut harness);
    let end = Point {
        x: VIEWPORT.0 - 10.0,
        y: VIEWPORT.1 / 2.0,
    };

    harness.click(end);
    harness.advance(Duration::from_millis(401));
    harness.click(end);
    harness.type_text("X");
    assert_eq!(value.get(), "foo barX", "401 ms apart is two single clicks");

    harness.advance(Duration::from_secs(1));
    harness.click(end);
    harness.click(Point {
        x: end.x - 5.0,
        ..end
    });
    harness.type_text("Y");
    assert_eq!(value.get(), "foo barXY", "5 px apart is two single clicks");
}

#[test]
fn a_click_right_after_a_drag_places_the_caret() {
    let (mut harness, value) = mounted("foo bar");
    focus(&mut harness);
    let start = Point {
        x: 2.0,
        y: VIEWPORT.1 / 2.0,
    };

    harness.advance(Duration::from_secs(1));
    harness.button_down(start);
    harness.move_to(Point {
        x: VIEWPORT.0 - 2.0,
        ..start
    });
    harness.button_up(Point {
        x: VIEWPORT.0 - 2.0,
        ..start
    });
    harness.click(start);
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "Xfoo bar",
        "the click after a drag is a single click, not a double click on \
         the drag's start"
    );
}

#[test]
fn a_blink_frame_damages_only_the_caret() {
    let (mut harness, _value) = mounted("");
    focus(&mut harness);
    harness.type_text("hi");
    harness.settle();

    // Everything has settled: a frame with a steady caret repaints nothing.
    let steady = harness.frame();
    assert!(
        steady.damage.is_empty() && steady.nodes_painted == 0,
        "the caret does not move on its own: {steady:?}"
    );

    // One blink later, only the caret node repaints.
    let blink = harness.advance(BLINK);
    assert_eq!(blink.nodes_painted, 1, "only the caret node repaints");
    assert_eq!(blink.damage.len(), 1, "the blink damages one rectangle");
    let caret = blink.damage[0];
    assert!(
        caret.width <= 4,
        "the caret is a pixel wide, not the whole input: {caret:?}"
    );
    assert!(caret.height <= 34, "the caret is one line tall: {caret:?}");
    harness.assert_matches_full_repaint();

    // And the next blink damages the same small area bringing it back.
    let back = harness.advance(BLINK);
    assert_eq!(back.nodes_painted, 1);
    assert_eq!(back.damage.len(), 1);
    assert!(back.damage[0].width <= 4 && back.damage[0].height <= 34);
}

#[test]
fn an_editing_frame_repaints_the_text_and_the_blink_stays_small() {
    let (mut harness, _value) = mounted("");
    focus(&mut harness);

    harness.type_text("a");
    let report = harness.frame();
    assert!(
        !report.damage.is_empty(),
        "typing repaints the text the frame the key arrives"
    );
    harness.assert_matches_full_repaint();

    harness.settle();
    let steady = harness.frame();
    assert!(steady.damage.is_empty() && steady.nodes_painted == 0);
    let blink = harness.advance(BLINK);
    assert_eq!(blink.nodes_painted, 1, "the blink repaints the caret alone");
    assert!(blink.damage.iter().all(is_small_caret));
}

#[test]
fn scrolling_keeps_the_caret_inside_the_input() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    let long = "0123456789".repeat(6);
    harness.type_text(&long);
    harness.settle();
    assert_eq!(value.get(), long);

    // The caret sits past the right edge of the text, which is wider than
    // the input, so the input has to scroll for the blink to stay visible.
    let blink = harness.advance(BLINK);
    assert_eq!(
        blink.damage.len(),
        1,
        "the blink still damages one rectangle"
    );
    let caret = blink.damage[0];
    assert!(is_small_caret(&caret));
    assert!(
        caret.x + caret.width <= VIEWPORT.0 as u32,
        "the caret stays inside the input while the text scrolls: {caret:?}"
    );
}

#[test]
fn trailing_spaces_keep_the_caret_inside_the_input() {
    let (mut harness, _value) = mounted("");
    focus(&mut harness);
    harness.type_text(&"0123456789".repeat(4));
    harness.type_text(&" ".repeat(12));
    harness.settle();

    let (fills, _) = painted(&mut harness);
    let caret = fills.last().expect("the focused input paints its caret");
    assert!(
        caret.x1 <= VIEWPORT.0 && caret.x0 > VIEWPORT.0 - 4.0,
        "spaces past the text's ink still scroll the caret to the right \
         edge: {caret:?}"
    );
}

/// A rectangle small enough to be a caret and nothing else.
fn is_small_caret(rect: &PixelRect) -> bool {
    rect.width <= 4 && rect.height <= 34
}

#[test]
fn the_placeholder_shows_while_the_text_is_empty() {
    let value = RwSignal::new(String::new());
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        text_input(value.clone())
            .width(px(VIEWPORT.0))
            .height(px(VIEWPORT.1))
            .placeholder("Type here")
    });
    harness.frame();
    harness.settle();
    harness.assert_matches_full_repaint();

    harness.type_text("hi");
    harness.settle();
    assert!(
        !harness.png().is_empty(),
        "the input renders with and without its placeholder"
    );
}

#[test]
fn editing_right_to_left_text_edits_the_signal() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("سلام");
    assert_eq!(value.get(), "سلام");
    harness.press_key(Key::Backspace);
    let remaining = value.get();
    assert_eq!(
        remaining.chars().count(),
        3,
        "backspace removes one grapheme"
    );
    assert!(remaining.chars().eq("سلام".chars().take(3)));
}

#[test]
fn the_caret_moves_visually_in_right_to_left_text_as_parley_reports() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("سلام");
    let caret_width = 1.0;

    // The caret starts at the end of the text, which in a right-to-left run
    // is its visual left edge.
    let end = editor
        .cursor_geometry(caret_width)
        .expect("the editor has a caret");

    editor.move_right();
    let after_right = editor
        .cursor_geometry(caret_width)
        .expect("the caret is still there");
    assert!(
        after_right.x0 > end.x0,
        "moving right moves the caret visually right, even though it is \
         moving towards the logical start: {} -> {}",
        end.x0,
        after_right.x0
    );

    editor.move_left();
    editor.move_left();
    let after_left = editor
        .cursor_geometry(caret_width)
        .expect("the caret is still there");
    assert!(
        after_left.x0 < after_right.x0,
        "moving left moves the caret visually left: {} -> {}",
        after_right.x0,
        after_left.x0
    );
    assert!(
        (after_left.x0 - end.x0).abs() < 1.0,
        "the caret lands on the boundaries parley reported before: {} vs {}",
        after_left.x0,
        end.x0
    );
}

#[test]
fn an_empty_commit_removes_the_preedit_and_keeps_the_selection() {
    let value = RwSignal::new(String::from("abc"));
    let editor = Editor::new(value.clone());
    editor.set_style(&TextStyle::default());
    editor.set_text("abc");
    editor.select_all();

    editor.commit("");
    assert_eq!(value.get(), "abc", "committing nothing deletes nothing");
    assert_eq!(editor.selection(), 0..3, "the selection stays");

    editor.compose("か", None);
    editor.commit("");
    assert!(!editor.is_composing(), "the preedit is gone");
    assert_eq!(
        value.get(),
        "",
        "the composition took the selection's place"
    );
}

#[test]
fn an_outside_write_replaces_the_text_and_moves_the_caret_to_the_end() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value.clone());
    editor.set_style(&TextStyle::default());

    value.set(String::from("héllo"));
    editor.set_text(&value.get());
    editor.insert("!");
    assert_eq!(
        editor.text(),
        "héllo!",
        "the caret sits at the end after an outside write"
    );

    editor.set_text("short");
    assert_eq!(editor.selection(), 5..5, "the caret is at the new end");
}

#[test]
fn deleting_a_line_break_cuts_its_paragraphs_into_one() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("ab\n");

    editor.move_to_start();
    editor.move_right();
    editor.move_right();
    editor.delete();
    assert_eq!(editor.text(), "ab", "the delete took the line break");

    // The paragraph the break ended is one with the empty one that
    // followed, so another delete finds no break past the caret.
    editor.delete();
    assert_eq!(editor.text(), "ab", "nothing is left after the caret");

    editor.move_down();
    editor.insert("X");
    assert_eq!(
        editor.text(),
        "abX",
        "the caret stays at the end of the one paragraph"
    );
}

#[test]
fn a_word_delete_at_a_paragraph_end_takes_the_break_and_the_next_word() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("\nab cd");

    editor.move_to_start();
    editor.delete_word();
    assert_eq!(
        editor.text(),
        "cd",
        "the delete reached from the empty first paragraph across \
         the break and through the word and its trailing space"
    );
}

#[test]
fn a_word_backspace_at_a_paragraph_start_reaches_the_previous_word() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("ab\ncd");

    editor.move_to_start();
    editor.move_right();
    editor.move_right();
    editor.move_right();
    editor.backspace_word();
    assert_eq!(
        editor.text(),
        "cd",
        "the backspace reached from the start of the second line \
         back through the word on the first"
    );
}

#[test]
fn a_preedit_update_that_shrinks_keeps_the_paragraphs_in_bounds() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());

    editor.compose("あいう", None);
    editor.compose("あ", None);
    editor.move_down();
    assert_eq!(
        editor.raw_text(),
        "あ",
        "the paragraphs the smaller preedit left still reach the text"
    );
}

#[test]
fn a_backspace_after_an_emoji_takes_the_emoji_and_not_the_line_break() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("ab\u{1F600}\ncd");

    editor.move_to_start();
    editor.move_right();
    editor.move_right();
    editor.move_right();
    editor.backspace();
    assert_eq!(
        editor.text(),
        "ab\ncd",
        "the emoji goes whole, the break after it stays"
    );
}

#[test]
fn a_backspace_over_a_carriage_return_takes_the_whole_break() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("ab\r\ncd");

    editor.move_to_start();
    editor.move_right();
    editor.move_right();
    editor.move_right();
    editor.backspace();
    assert_eq!(
        editor.text(),
        "abcd",
        "the carriage return and the line break it starts go together"
    );
}

#[test]
fn a_preedit_of_only_a_line_break_anchors_the_ime_area() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());

    editor.compose("\n", None);
    let area = editor.ime_area();
    assert!(
        area.y1 > area.y0 && area.x1 >= area.x0,
        "the area falls back to the caret when the preedit holds no glyphs"
    );
}

#[test]
fn a_preedit_cursor_inside_a_character_snaps_to_a_boundary() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());

    editor.compose("あいう", Some((5, 2)));
    let raw = editor.raw_text();
    assert_eq!(
        editor.selection(),
        0..3,
        "the preedit cursor snapped back to the boundaries of the \
         characters it was inside, of {raw:?}"
    );
}

#[test]
fn an_insert_of_several_lines_leaves_the_caret_on_the_last_line() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.insert("one\ntwo");

    let line = TextStyle::default().size * TextStyle::default().line_height;
    let caret = editor.cursor_geometry(1.0).expect("the editor has a caret");
    assert!(
        caret.y0 >= line - 1.0,
        "the caret sits on the second line, not the first: {caret:?}"
    );
}

/// Returns the rectangles and glyph runs of the current display list.
///
/// The frame that builds the list changes nothing when the harness has
/// settled, so the list is the one the last real frame painted.
fn painted(harness: &mut Harness) -> (Vec<Rect>, Vec<Color>) {
    let output = harness.app().frame();
    let mut fills = Vec::new();
    let mut glyph_colors = Vec::new();
    for item in output.list.items() {
        match item {
            DisplayItem::Op(PaintOp::FillRect { rect, .. }) => fills.push(*rect),
            DisplayItem::Op(PaintOp::Glyphs {
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) => glyph_colors.push(*color),
            _ => {}
        }
    }
    (fills, glyph_colors)
}

#[test]
fn an_edit_moves_the_caret_in_the_frame_that_shows_the_text() {
    let (mut harness, _value) = mounted("");
    focus(&mut harness);

    harness.type_text("ab");
    harness.frame();
    assert!(
        !harness.woken(),
        "placing the caret in the apply step asks for no second frame"
    );
    let next = harness.frame();
    assert!(
        next.nodes_painted == 0 && next.damage.is_empty(),
        "the frame that painted the text also placed the caret: {next:?}"
    );
}

#[test]
fn a_selection_in_scrolled_text_paints_over_its_glyphs() {
    let (mut harness, _value) = mounted("");
    focus(&mut harness);
    harness.type_text(&"0123456789".repeat(6));
    harness.settle();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..3 {
        harness.press_key_with(Key::ArrowLeft, shift);
    }
    harness.settle();

    let (fills, _) = painted(&mut harness);
    let selection = fills
        .iter()
        .find(|rect| rect.width() > 4.0)
        .expect("three selected digits paint a selection");
    assert!(
        selection.x0 >= 0.0 && selection.x1 <= VIEWPORT.0,
        "the selection scrolls with the text it covers: {selection:?}"
    );
}

#[test]
fn an_outside_write_repaints_without_running_layout() {
    let (mut harness, value) = mounted("one");
    harness.settle();

    value.set(String::from("two"));
    let report = harness.frame();
    assert!(
        !report.layout_ran,
        "the input's size does not hang on its text"
    );
    assert!(report.nodes_painted > 0, "the new text is painted");
}

#[test]
fn the_placeholder_paints_in_the_muted_text_color() {
    let value = RwSignal::new(String::new());
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        text_input(value.clone())
            .width(px(VIEWPORT.0))
            .height(px(VIEWPORT.1))
            .placeholder("Type here")
    });
    harness.settle();

    let (_, colors) = painted(&mut harness);
    let muted = Theme::light().color(ColorToken::TEXT_MUTED);
    assert!(!colors.is_empty(), "the placeholder paints");
    assert!(colors.iter().all(|color| *color == muted));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn alt_gr_types_its_character_and_control_does_not() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    let alt_gr = Modifiers {
        control: true,
        alt: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character(String::from("@")), alt_gr);
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character(String::from("x")), control);
    harness.press_key_with(Key::Character(String::from("a")), alt_gr);
    assert_eq!(
        value.get(),
        "@a",
        "AltGr types even the letter Control selects everything with, and a \
         Control shortcut types nothing"
    );
}

#[test]
fn an_input_is_one_line_tall_without_a_height() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        panel()
            .column()
            .child(text_input(bound.clone()).width(px(VIEWPORT.0)))
    });
    harness.frame();
    harness.settle();

    let line = TextStyle::default().size * TextStyle::default().line_height;
    let mut height = None;
    harness.app().visit_nodes(|_depth, type_name, rect| {
        if type_name.rsplit("::").next() == Some("TextInput") {
            height = Some(rect.height());
        }
    });
    let height = height.expect("the input lays out");
    assert!(
        (height - line).abs() < 0.5,
        "the input measures one line tall: {height} against {line}"
    );
}

#[test]
fn a_word_drag_to_the_left_leaves_the_caret_at_the_dragged_end() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("alpha beta gamma");
    let width = editor.layout_size().width;

    editor.select_word_at_point(width - 4.0, 5.0);
    editor.extend_to_point(4.0, 5.0);
    assert_eq!(editor.selection(), 0..16, "the drag takes in every word");
    let caret = editor.cursor_geometry(1.0).expect("a caret");
    assert!(
        caret.x0 < 1.0,
        "the caret follows the pointer to the left end: {caret:?}"
    );

    editor.extend_right();
    assert_eq!(
        editor.selection(),
        1..16,
        "Shift and Right move the dragged end, not the double click's"
    );
}

#[test]
fn an_input_composing_a_line_break_keeps_its_first_line_in_view() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        panel()
            .column()
            .child(text_input(bound.clone()).width(px(VIEWPORT.0)))
    });
    harness.frame();
    harness.click(Point { x: 60.0, y: 5.0 });
    harness.settle();

    harness.event(InputEvent::ImePreedit {
        text: String::from("one\ntwo"),
        cursor: Some((7, 7)),
    });
    harness.settle();

    let output = harness.app().frame();
    let mut top = f32::INFINITY;
    for item in output.list.items() {
        if let DisplayItem::Op(PaintOp::Glyphs { origin, run, .. }) = item {
            for glyph in &run.glyphs {
                top = top.min(origin.y + glyph.y);
            }
        }
    }
    assert!(
        top > 0.0 && top < VIEWPORT.1,
        "the one-line input never scrolls up or down, so the first line's \
         baseline stays inside it: {top}"
    );
}

#[test]
fn an_input_method_commit_with_line_breaks_types_one_line() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.event(InputEvent::ImeCommit {
        text: String::from("one\ntwo\r\nthree"),
    });
    assert_eq!(value.get(), "one two three", "each break becomes a space");
}

#[test]
fn an_outside_write_with_line_breaks_shows_one_line() {
    let (mut harness, value) = mounted("");
    harness.settle();

    value.set(String::from("one\ntwo\u{2028}three"));
    harness.settle();
    assert_eq!(
        value.get(),
        "one two three",
        "the input writes the one line it kept back to the signal"
    );
}

/// One thing the property test does to an input.
#[derive(Clone, Debug)]
enum Op {
    /// Types a short string.
    Type(String),
    /// Presses a key, with Shift held when the flag is set.
    Key(Key, bool),
    /// Presses a key with Control held, and Shift when the flag is set.
    WordKey(Key, bool),
    /// Presses Alt and Backspace.
    AltBackspace,
    /// Selects everything with the command modifier.
    SelectAll,
    /// Writes the bound signal from outside.
    Write(String),
    /// Undoes with the command key.
    Undo,
    /// Redoes with the command key and Shift.
    Redo,
}

/// A short piece of text, mixed scripts and whitespace included.
fn any_text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        proptest::char::any().prop_filter("printable only", |c| !c.is_control()),
        0..4,
    )
    .prop_map(String::from_iter)
}

fn any_key() -> impl Strategy<Value = Key> {
    prop_oneof![
        Just(Key::Backspace),
        Just(Key::Delete),
        Just(Key::ArrowLeft),
        Just(Key::ArrowRight),
        Just(Key::Home),
        Just(Key::End),
    ]
}

fn any_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => any_text().prop_map(Op::Type),
        4 => (any_key(), any::<bool>()).prop_map(|(key, shift)| Op::Key(key, shift)),
        2 => (any_key(), any::<bool>()).prop_map(|(key, shift)| Op::WordKey(key, shift)),
        1 => Just(Op::AltBackspace),
        1 => Just(Op::SelectAll),
        1 => any_text().prop_map(Op::Write),
        1 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

/// Applies `op` to the reference editor, the way the input's handlers and
/// its binding do.
fn apply_to_reference(editor: &Editor, op: &Op) {
    match op {
        Op::Type(text) => text.chars().for_each(|c| editor.insert(&c.to_string())),
        Op::Key(key, shift) => match (key, shift) {
            (Key::Backspace, _) => editor.backspace(),
            (Key::Delete, _) => editor.delete(),
            (Key::ArrowLeft, false) => editor.move_left(),
            (Key::ArrowLeft, true) => editor.extend_left(),
            (Key::ArrowRight, false) => editor.move_right(),
            (Key::ArrowRight, true) => editor.extend_right(),
            (Key::Home, false) => editor.move_to_start(),
            (Key::Home, true) => editor.extend_to_start(),
            (Key::End, false) => editor.move_to_end(),
            (Key::End, true) => editor.extend_to_end(),
            _ => unreachable!("the strategy makes no other keys"),
        },
        Op::WordKey(key, shift) => match (key, shift) {
            (Key::Backspace, _) => editor.backspace_word(),
            (Key::Delete, _) => editor.delete_word(),
            (Key::ArrowLeft, false) => editor.move_word_left(),
            (Key::ArrowLeft, true) => editor.extend_word_left(),
            (Key::ArrowRight, false) => editor.move_word_right(),
            (Key::ArrowRight, true) => editor.extend_word_right(),
            (Key::Home, false) => editor.move_to_start(),
            (Key::Home, true) => editor.extend_to_start(),
            (Key::End, false) => editor.move_to_end(),
            (Key::End, true) => editor.extend_to_end(),
            _ => unreachable!("the strategy makes no other keys"),
        },
        Op::AltBackspace => editor.backspace_word(),
        Op::SelectAll => editor.select_all(),
        // The input applies an outside write only when it changes the text.
        Op::Write(text) if !editor.has_text(text) => editor.set_text(text),
        Op::Write(_) => {}
        Op::Undo => editor.undo(),
        Op::Redo => editor.redo(),
    }
}

/// Applies `op` to the input through the harness.
fn apply_to_input(harness: &mut Harness, value: &RwSignal<String>, op: &Op) {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    match op {
        Op::Type(text) => harness.type_text(text),
        Op::Key(key, shift) => harness.press_key_with(
            key.clone(),
            Modifiers {
                shift: *shift,
                ..Modifiers::default()
            },
        ),
        Op::WordKey(key, shift) => harness.press_key_with(
            key.clone(),
            Modifiers {
                shift: *shift,
                ..control
            },
        ),
        Op::AltBackspace => harness.press_key_with(
            Key::Backspace,
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        ),
        Op::SelectAll => harness.press_key_with(Key::Character(String::from("a")), command()),
        Op::Write(text) => value.set(text.clone()),
        Op::Undo => harness.press_key_with(Key::Character(String::from("z")), command()),
        Op::Redo => harness.press_key_with(
            Key::Character(String::from("z")),
            Modifiers {
                shift: true,
                ..command()
            },
        ),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_edits_keep_the_signal_in_step(ops in proptest::collection::vec(any_op(), 0..30)) {
        let (mut harness, value) = mounted("");
        focus(&mut harness);
        let reference = Editor::single_line(RwSignal::new(String::new()));
        reference.set_style(&TextStyle::default());

        for op in &ops {
            apply_to_input(&mut harness, &value, op);
            harness.settle();
            apply_to_reference(&reference, op);
            prop_assert_eq!(
                value.get(),
                reference.text(),
                "the signal holds the text the edits made, after {:?}",
                op
            );
            let raw = reference.raw_text();
            let selection = reference.selection();
            prop_assert!(raw.is_char_boundary(selection.start));
            prop_assert!(raw.is_char_boundary(selection.end));
        }
    }
}

/// An upper bound on the undo steps one operation can make: a typed string
/// has fewer than four characters, and each may start a step.
const STEPS_PER_OP: usize = 4;

/// The most operations the undo property applies, so that even when every
/// one makes [`STEPS_PER_OP`] steps they fit the editor's history of 100.
const MAX_UNDO_OPS: usize = 100 / STEPS_PER_OP;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn undoing_every_step_returns_to_the_last_outside_write_and_redo_returns(
        ops in proptest::collection::vec(any_op(), 0..=MAX_UNDO_OPS)
    ) {
        let reference = Editor::new(RwSignal::new(String::new()));
        reference.set_style(&TextStyle::default());
        let ops: Vec<Op> = ops
            .into_iter()
            .filter(|op| !matches!(op, Op::Undo | Op::Redo))
            .collect();
        let mut baseline = String::new();
        for op in &ops {
            if let Op::Write(text) = op
                && !reference.has_text(text)
            {
                baseline = text.clone();
            }
            apply_to_reference(&reference, op);
        }
        let end = reference.text();

        for _ in 0..=STEPS_PER_OP * ops.len() {
            reference.undo();
        }
        prop_assert_eq!(reference.text(), baseline, "undo walks back to the last outside write");
        for _ in 0..=STEPS_PER_OP * ops.len() {
            reference.redo();
        }
        prop_assert_eq!(reference.text(), end, "redo walks forward to where the edits ended");
    }
}

#[test]
fn an_input_paints_its_own_background_and_border() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        panel().child(
            text_input(bound.clone())
                .width(px(200.0))
                .height(px(32.0))
                .background(Color::rgb(30, 31, 36))
                .border(1.0)
                .border_color(Color::rgb(70, 74, 88)),
        )
    });
    harness.frame();
    harness.settle();

    let output = harness.app().frame();
    let mut background = false;
    let mut border = false;
    for item in output.list.items() {
        match item {
            DisplayItem::Op(PaintOp::FillRect {
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) => {
                background |= *color == Color::rgb(30, 31, 36);
            }
            DisplayItem::Op(PaintOp::StrokeRect {
                brush: smudge_core::brush::Brush::Solid(color),
                width,
                ..
            }) => {
                border |= *color == Color::rgb(70, 74, 88) && *width == 1.0;
            }
            _ => {}
        }
    }
    assert!(background, "the input painted no background");
    assert!(border, "the input painted no border");
}

#[test]
fn scrolled_selected_text_never_covers_the_border() {
    let border = Color::rgb(200, 30, 30);
    let value = RwSignal::new("W".repeat(60));
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        panel().padding(px(10.0)).child(
            text_input(bound.clone())
                .width(px(120.0))
                .height(px(32.0))
                .background(Color::rgb(30, 31, 36))
                .border(1.0)
                .border_color(border),
        )
    });
    harness.frame();
    harness.click(Point { x: 60.0, y: 26.0 });
    harness.press_key(Key::End);
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.settle();
    harness.assert_matches_full_repaint();

    let (left, top, right, bottom) = (10, 10, 130, 42);
    for y in 0..VIEWPORT.1 as u32 {
        for x in 0..VIEWPORT.0 as u32 {
            let inside = (left..right).contains(&x) && (top..bottom).contains(&y);
            let ring = inside && (x == left || x == right - 1 || y == top || y == bottom - 1);
            let pixel = harness.pixel(x, y).expect("the pixel lies on the surface");
            if !inside {
                assert_eq!(pixel, [255; 4], "text drew outside the field at {x}, {y}");
            } else if ring {
                let [r, g, b, _] = pixel;
                assert_eq!(
                    (r, g, b),
                    (200, 30, 30),
                    "text covered the border at {x}, {y}"
                );
            }
        }
    }
}

/// Returns the vertical centers of the selection fills the next frame
/// paints, telling them apart from other fills by the selection's alpha.
fn selection_rows(harness: &mut Harness) -> Vec<f32> {
    harness.settle();
    let output = harness.app().frame();
    output
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if color.a == 96 => Some((rect.y0 + rect.y1) / 2.0),
            _ => None,
        })
        .collect()
}

#[test]
fn only_the_focused_field_shows_its_selection() {
    let first = RwSignal::new(String::from("first field"));
    let second = RwSignal::new(String::from("second field"));
    let (one, two) = (first.clone(), second.clone());
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        panel()
            .column()
            .child(text_input(one.clone()).width(px(200.0)).height(px(32.0)))
            .child(text_input(two.clone()).width(px(200.0)).height(px(32.0)))
    });
    harness.frame();
    let select_all = |harness: &mut Harness| {
        harness.press_key_with(Key::Character(String::from("a")), command());
    };

    harness.click(Point { x: 60.0, y: 16.0 });
    select_all(&mut harness);
    let rows = selection_rows(&mut harness);
    assert!(!rows.is_empty(), "the focused field shows its selection");
    assert!(rows.iter().all(|&y| y < 32.0), "{rows:?}");

    harness.click(Point { x: 60.0, y: 48.0 });
    assert_eq!(
        selection_rows(&mut harness),
        Vec::<f32>::new(),
        "the field that lost the focus hides its selection"
    );

    select_all(&mut harness);
    let rows = selection_rows(&mut harness);
    assert!(
        !rows.is_empty(),
        "the newly focused field shows its selection"
    );
    assert!(rows.iter().all(|&y| y >= 32.0), "{rows:?}");

    harness.press_key_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    let rows = selection_rows(&mut harness);
    assert!(
        !rows.is_empty() && rows.iter().all(|&y| y < 32.0),
        "the first field shows its kept selection again when the focus returns: {rows:?}"
    );
    harness.assert_matches_full_repaint();
}

/// Returns the input's semantics node.
fn input_node(harness: &mut Harness) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::TextInput)
        .expect("the window shows a text input")
}

/// Returns whether the next frame paints a caret, telling it apart from
/// other fills by its width.
fn paints_caret(harness: &mut Harness) -> bool {
    harness.settle();
    let output = harness.app().frame();
    output.list.items().iter().any(|item| {
        matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. }) if rect.width() == 1.0)
    })
}

#[test]
fn a_window_in_the_background_hides_the_selection_and_stops_the_blink() {
    let (mut harness, _value) = mounted("some text");
    focus(&mut harness);
    harness.press_key_with(Key::Character(String::from("a")), command());
    assert!(!selection_rows(&mut harness).is_empty());

    harness.event(InputEvent::WindowFocus(false));
    assert_eq!(selection_rows(&mut harness), Vec::<f32>::new());
    harness.settle();
    assert!(
        !harness.app().needs_frame(),
        "no caret blink wakes a window in the background"
    );
    assert_eq!(
        harness.app().next_deadline(),
        None,
        "no blink timer is left to wake the window"
    );
    assert_eq!(harness.advance(BLINK * 3).nodes_painted, 0);

    harness.event(InputEvent::WindowFocus(true));
    assert!(
        !selection_rows(&mut harness).is_empty(),
        "the selection shows again when the window comes back"
    );
    assert_eq!(
        harness.advance(BLINK).nodes_painted,
        1,
        "the caret blinks again when the window comes back"
    );
}

#[test]
fn the_caret_hides_in_a_background_window_and_shows_at_once_on_return() {
    let (mut harness, _value) = mounted("some text");
    focus(&mut harness);
    assert!(paints_caret(&mut harness));

    harness.event(InputEvent::WindowFocus(false));
    assert!(
        !paints_caret(&mut harness),
        "the caret hides in the background"
    );
    harness.event(InputEvent::WindowFocus(true));
    assert!(paints_caret(&mut harness));

    harness.advance(BLINK);
    assert!(!paints_caret(&mut harness), "the blink hid the caret");
    harness.event(InputEvent::WindowFocus(false));
    harness.settle();
    harness.event(InputEvent::WindowFocus(true));
    assert!(
        paints_caret(&mut harness),
        "the caret shows at once when the window comes back"
    );
}

#[test]
fn the_caret_shows_after_the_window_leaves_and_returns_within_one_frame() {
    let (mut harness, _value) = mounted("some text");
    focus(&mut harness);
    harness.advance(BLINK);
    assert!(!paints_caret(&mut harness), "the blink hid the caret");

    harness.event(InputEvent::WindowFocus(false));
    harness.event(InputEvent::WindowFocus(true));

    assert!(
        paints_caret(&mut harness),
        "the caret shows at once although no frame ran in the background"
    );
}

#[test]
fn the_caret_shows_after_the_focus_leaves_and_returns_within_one_frame() {
    let first = RwSignal::new(String::from("first"));
    let second = RwSignal::new(String::from("second"));
    let (one, two) = (first.clone(), second.clone());
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        panel()
            .column()
            .child(text_input(one.clone()).width(px(200.0)).height(px(32.0)))
            .child(text_input(two.clone()).width(px(200.0)).height(px(32.0)))
    });
    harness.frame();
    harness.click(Point { x: 60.0, y: 16.0 });
    harness.settle();
    harness.advance(BLINK);
    assert!(!paints_caret(&mut harness), "the blink hid the caret");

    harness.press_key(Key::Tab);
    harness.press_key_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );

    assert!(
        paints_caret(&mut harness),
        "the caret shows at once on the field the focus came back to"
    );
}

#[test]
fn a_scrolled_input_reports_its_caret_inside_the_field() {
    let (mut harness, _value) = mounted(&"long words ".repeat(12));
    focus(&mut harness);
    harness.press_key(Key::End);
    harness.settle();
    let node = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::TextInput)
        .expect("the input projects");
    let caret = node
        .text_selection
        .expect("the input reports its caret")
        .focus
        .byte;
    let run = node
        .text_runs
        .iter()
        .rev()
        .find(|run| run.start <= caret)
        .expect("a run holds the caret");
    let mut at = run.start;
    let mut x = run.bounds.x1;
    for (index, length) in run.character_lengths.iter().enumerate() {
        if at == caret {
            x = run.bounds.x0 + run.character_positions[index];
        }
        at += usize::from(*length);
    }
    assert!(
        x >= node.bounds.x0 && x <= node.bounds.x1,
        "the caret at {x} sits inside the field {:?}",
        node.bounds
    );
}

#[test]
fn a_padded_and_bordered_field_grows_around_its_line() {
    smudge_text::TextSystem::bundled_only().install();
    let mut harness = Harness::new(220.0, 90.0, 1.0, || {
        panel()
            .column()
            .child(text_input(RwSignal::new(String::from("24"))))
            .child(
                text_input(RwSignal::new(String::from("24")))
                    .padding(px(4.0))
                    .border(1.0),
            )
    });
    harness.settle();
    let mut heights = Vec::new();
    harness.app().visit_nodes(|_, type_name, rect| {
        if type_name.ends_with("TextInput") {
            heights.push(rect.height());
        }
    });
    assert_eq!(heights.len(), 2);
    assert_eq!(
        heights[1],
        heights[0] + 2.0 * 4.0 + 2.0 * 1.0,
        "the padding and the border sit around the line, not over it"
    );
}

/// Mounts an input bound to a fresh signal that holds its presses for
/// `hold`, and returns the harness and the signal.
fn held(initial: &str, hold: &PressHold) -> (Harness, RwSignal<String>) {
    let value = RwSignal::new(String::from(initial));
    let bound = value.clone();
    let held = hold.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        text_input(bound.clone())
            .width(px(VIEWPORT.0))
            .height(px(VIEWPORT.1))
            .press_hold(held.clone())
    });
    harness.frame();
    (harness, value)
}

#[test]
fn a_claimed_press_places_the_caret_when_the_hold_ends_as_a_click() {
    let hold = PressHold::new();
    let (mut harness, value) = held("word", &hold);
    focus(&mut harness);
    harness.press_key(Key::End);
    harness.settle();
    let at_end = input_node(&mut harness).text_selection;

    hold.claim();
    harness.click(Point {
        x: 1.0,
        y: VIEWPORT.1 / 2.0,
    });
    assert_eq!(
        value.get(),
        "word",
        "a press a hold claimed edits nothing while it is held"
    );
    assert_eq!(
        input_node(&mut harness).text_selection,
        at_end,
        "the claimed press moved no caret while the hold stood"
    );

    hold.click();
    harness.frame();
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "Xword",
        "the click placed the caret where the press began"
    );
}

#[test]
fn clicks_that_arrive_late_are_as_far_apart_as_they_were() {
    for held_back in [false, true] {
        for (apart, late, expected) in [(100, 700, "foo X"), (500, 0, "foo barX")] {
            let hold = PressHold::new();
            let (mut harness, value) = held("foo bar", &hold);
            focus(&mut harness);
            harness.advance(Duration::from_secs(1));
            let begun = harness.app().now();
            for (time, wait) in [(begun, late), (begun + Duration::from_millis(apart), 0)] {
                if held_back {
                    hold.claim();
                }
                let position = Point {
                    x: VIEWPORT.0 - 10.0,
                    y: VIEWPORT.1 / 2.0,
                };
                let button = PointerButton::Primary;
                let pointer = Pointer::MOUSE.with_time(time);
                harness.event(InputEvent::PointerDown {
                    position,
                    button,
                    pointer,
                });
                harness.event(InputEvent::PointerUp {
                    position,
                    button,
                    pointer,
                });
                hold.click();
                harness.advance(Duration::from_millis(wait));
            }
            harness.type_text("X");
            assert_eq!(
                value.get(),
                expected,
                "{apart} ms apart, held back: {held_back}"
            );
        }
    }
}

#[test]
fn a_hold_that_ends_as_a_drag_leaves_the_caret_where_it_was() {
    let hold = PressHold::new();
    let (mut harness, value) = held("word", &hold);
    focus(&mut harness);
    harness.press_key(Key::End);

    hold.claim();
    harness.click(Point {
        x: 1.0,
        y: VIEWPORT.1 / 2.0,
    });
    hold.release();
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "wordX",
        "the drag left the caret at the end of the text"
    );
}

#[test]
fn a_claimed_hold_hides_the_caret_until_it_ends() {
    let hold = PressHold::new();
    let (mut harness, _value) = held("word", &hold);
    focus(&mut harness);
    assert!(
        paints_caret(&mut harness),
        "a focused field paints its caret"
    );

    hold.claim();
    assert!(
        !paints_caret(&mut harness),
        "a hold that claimed the press hides the caret while it holds"
    );

    hold.release();
    assert!(
        paints_caret(&mut harness),
        "the caret came back with the hold"
    );
}

#[test]
fn an_input_method_waits_while_a_hold_claims_the_press() {
    let hold = PressHold::new();
    let (mut harness, value) = held("word", &hold);
    focus(&mut harness);
    harness.press_key(Key::End);

    hold.claim();
    harness.event(InputEvent::ImePreedit {
        text: String::from("pre"),
        cursor: Some((1, 1)),
    });
    harness.frame();
    let (rects, _) = painted(&mut harness);
    assert!(
        !rects.iter().any(is_underline),
        "a composition waits while a hold claims the press"
    );

    ime_commit(&mut harness, "X");
    harness.frame();
    assert_eq!(
        value.get(),
        "word",
        "a commit waits while a hold claims the press"
    );

    hold.release();
    ime_commit(&mut harness, "X");
    assert_eq!(
        value.get(),
        "wordX",
        "the input method edits once the hold ends"
    );
}

#[test]
fn a_click_that_waited_for_its_hold_keeps_its_press_time() {
    let hold = PressHold::new();
    let value = RwSignal::new(String::from("word"));
    let bound = value.clone();
    let (ended, held) = (hold.clone(), hold.clone());
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        let ended = ended.clone();
        panel()
            .on_key(move |_| {
                ended.click();
                Handled::Yes
            })
            .child(
                text_input(bound.clone())
                    .width(px(VIEWPORT.0))
                    .height(px(VIEWPORT.1))
                    .press_hold(held.clone()),
            )
    });
    harness.frame();
    focus(&mut harness);

    hold.claim();
    harness.click(Point {
        x: 1.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.advance(Duration::from_millis(350));
    harness.press_key(Key::Other);
    harness.advance(Duration::from_millis(100));
    harness.click(Point {
        x: 1.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.frame();
    let selection = input_node(&mut harness).text_selection;
    assert!(
        selection.is_some_and(|selection| selection.anchor == selection.focus),
        "the second click sits outside the double-click time of the hold's press"
    );
}

/// Finds the solid caret pixels, without rendering another frame. The empty
/// field has no text or selection that could use this color.
fn first_frame_caret_bounds(harness: &Harness, color: Color) -> Option<Rect> {
    let mut bounds: Option<Rect> = None;
    for y in 0..100 {
        for x in 0..160 {
            if harness.pixel(x, y) == Some([color.r, color.g, color.b, color.a]) {
                let pixel = Rect::new(x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0);
                bounds = Some(bounds.map_or(pixel, |bounds| bounds.union(pixel)));
            }
        }
    }
    bounds
}

#[test]
fn a_visible_blink_uses_the_layout_of_the_same_frame() {
    use smudge_core::style::{Edges, Length, WritingDirection};

    let marker = Color::rgb(242, 32, 139);
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let height = RwSignal::new(30.0);
        let mut harness = Harness::new(160.0, 100.0, 1.0, {
            let height = height.clone();
            move || {
                let height = height.clone();
                panel().child(
                    text_input(RwSignal::new(String::new()))
                        .writing_direction(direction)
                        .text_color(marker)
                        .absolute()
                        .inset(Edges {
                            left: px(15.0),
                            right: px(15.0),
                            bottom: px(5.0),
                            ..Edges::all(Length::auto())
                        })
                        .height(move || px(height.get())),
                )
            }
        });
        harness.frame();
        harness.click(Point { x: 80.0, y: 77.0 });
        harness.settle();
        let before = first_frame_caret_bounds(&harness, marker).expect("initial visible caret");
        harness.advance(BLINK);
        assert!(
            first_frame_caret_bounds(&harness, marker).is_none(),
            "blink hid the caret"
        );
        height.set(72.0);
        harness.advance(BLINK);
        let after = first_frame_caret_bounds(&harness, marker).expect("the blink shows the caret");
        assert!(
            after.y0 < before.y0 - 12.0,
            "{direction:?}: the first visible frame moves the caret with the field: {before:?} -> {after:?}"
        );
    }
}

#[test]
fn focus_and_padding_changes_use_the_new_caret_geometry_on_the_first_frame() {
    use smudge_core::style::WritingDirection;
    let marker = Color::rgb(242, 32, 139);
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let mount = |padding: RwSignal<f32>| {
            let mut h = Harness::new(160.0, 100.0, 1.0, move || {
                let padding = padding.clone();
                panel().child(
                    text_input(RwSignal::new(String::new()))
                        .writing_direction(direction)
                        .padding(move || px(padding.get()).into())
                        .width(px(140.0))
                        .height(px(70.0))
                        .text_color(marker),
                )
            });
            h.frame();
            h
        };
        let padding = RwSignal::new(3.0);
        let mut changed = mount(padding.clone());
        let mut reference = mount(RwSignal::new(20.0));
        let click = Point { x: 60.0, y: 30.0 };
        reference.click(click);
        reference.settle();
        padding.set(20.0);
        changed.click(click);
        changed.frame();
        let correct =
            first_frame_caret_bounds(&reference, marker).expect("reference caret is visible");
        assert_eq!(
            first_frame_caret_bounds(&changed, marker),
            Some(correct),
            "{direction:?}: focus and content-only layout change show the new caret together"
        );
    }
}

#[test]
fn the_caret_uses_the_same_animated_text_color_on_the_same_frame() {
    use smudge_core::animation::Spring;
    use smudge_core::app::{App, AppConfig, RepaintMode};
    use smudge_core::geometry::Size;
    use smudge_core::timer::VirtualClock;

    let before = Color::rgb(180, 30, 40);
    let after = Color::rgb(30, 60, 220);
    let shade = RwSignal::new(before);
    let read = shade.clone();
    let clock = VirtualClock::new(web_time::Instant::now());
    let mut app = App::with_clock(
        AppConfig {
            viewport: Size::new(160.0, 44.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        clock.clone().into(),
        move || {
            text_input(RwSignal::new(String::from("Color")))
                .autofocus()
                .text_color(move || read.get().into())
                .transition(Spring::SMOOTH)
        },
    );
    app.frame();
    app.frame();
    shade.set(after);
    app.frame();
    clock.advance(Duration::from_millis(50));
    let output = app.frame();
    let text = output
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs {
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) => Some(*color),
            _ => None,
        })
        .expect("the app painted text");
    let caret = output
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if rect.width() <= 1.0 => Some(*color),
            _ => None,
        })
        .expect("a visible caret paints");
    assert_ne!(text, before, "the spring has begun");
    assert_ne!(text, after, "the spring is still moving");
    assert_eq!(
        caret, text,
        "the same frame resolves one animated color for text and caret"
    );
}

#[test]
fn hiding_and_showing_a_long_input_preserves_its_scroll_position() {
    let hidden = RwSignal::new(false);
    let read = hidden.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        panel().child(
            text_input(RwSignal::new("0123456789".repeat(8)))
                .hidden(move || read.get())
                .width(px(VIEWPORT.0))
                .height(px(VIEWPORT.1)),
        )
    });
    harness.frame();
    focus(&mut harness);
    harness.press_key(Key::Home);
    harness.settle();
    harness.press_key(Key::ArrowRight);
    harness.press_key(Key::ArrowRight);
    harness.settle();
    let (fills, _) = painted(&mut harness);
    let caret = fills.last().expect("the focused field paints a caret");
    assert!(
        caret.x0 > 5.0 && caret.x1 < 50.0,
        "the caret is inside the first page: {caret:?}"
    );
    harness.event(InputEvent::WindowFocus(false));
    harness.settle();
    let first_glyph_x = |harness: &mut Harness| {
        harness
            .app()
            .frame()
            .list
            .items()
            .iter()
            .find_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs { origin, run, .. }) => {
                    run.glyphs.first().map(|glyph| origin.x + glyph.x)
                }
                _ => None,
            })
            .expect("the field painted glyphs")
    };
    let first = first_glyph_x(&mut harness);
    assert!(
        (0.0..5.0).contains(&first),
        "the first glyph is not scrolled away: {first}"
    );
    let before = harness.png();

    hidden.set(true);
    harness.frame();
    assert!(harness.png() != before, "the field was hidden");
    hidden.set(false);
    harness.frame();
    assert_eq!(
        first_glyph_x(&mut harness),
        first,
        "a hidden box cannot pull the caret's scroll into zero width"
    );
    assert!(
        harness.png() == before,
        "a hidden box cannot pull the caret's scroll into zero width"
    );
}

#[test]
fn a_long_press_selects_the_word_and_a_drag_extends_it() {
    let (mut harness, value) = mounted("foo bar");
    let point = Point {
        x: 40.0,
        y: VIEWPORT.1 / 2.0,
    };
    harness.touch_down(1, point);
    harness.advance(Duration::from_millis(500));
    harness.touch_up(1, point);
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "foo X",
        "the word under the finger was selected"
    );

    harness.touch_down(1, point);
    harness.advance(Duration::from_millis(500));
    harness.touch_move(1, Point { x: 1.0, ..point });
    harness.touch_up(1, Point { x: 1.0, ..point });
    harness.type_text("Y");
    assert_eq!(value.get(), "Y", "the drag took the first word in too");
}

#[test]
fn a_tap_places_the_caret_and_focuses_the_input() {
    let (mut harness, value) = mounted("foo bar");
    let point = Point {
        x: 1.0,
        y: VIEWPORT.1 / 2.0,
    };
    harness.touch_down(1, point);
    harness.touch_up(1, point);
    harness.type_text("X");
    assert_eq!(value.get(), "Xfoo bar");
}

#[test]
fn an_input_lets_go_of_a_finger_that_was_taken_away() {
    let (mut harness, value) = mounted("foo bar");
    let point = Point {
        x: 1.0,
        y: VIEWPORT.1 / 2.0,
    };
    harness.touch_down(1, point);
    harness.touch_cancel(1);
    harness.move_to(point);
    harness.move_to(Point {
        x: VIEWPORT.0 - 1.0,
        ..point
    });
    harness.type_text("X");
    assert!(value.get().contains("foo bar"), "{:?}", value.get());
}
