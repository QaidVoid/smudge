//! Multi-line editing, through the headless harness and the editor
//! directly.
//!
//! The harness tests cover what a user does with an area: pressing Enter,
//! pasting multi-line text, moving between lines and pages, and typing past
//! the area's height. The editor-level tests cover the vertical movement
//! rules over paragraphs, which only parley's geometry can exercise.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{ClipboardAction, Handled, InputEvent, Key, Modifiers};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::semantics::Role;
use smudge_core::style::{Length, px};
use smudge_test::Harness;
use smudge_text::{Editor, TextAreaExt, TextStyle, text_area};

/// The viewport of a plain area harness, in logical pixels.
const VIEWPORT: (f32, f32) = (200.0, 100.0);

/// How long the caret stays visible or hidden in one blink, the same period
/// the area uses.
const BLINK: Duration = Duration::from_millis(530);

/// Mounts an area bound to a fresh signal, and returns the harness and the
/// signal.
fn mounted(initial: &str) -> (Harness, RwSignal<String>) {
    let value = RwSignal::new(String::from(initial));
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        text_area(bound.clone())
            .width(px(VIEWPORT.0))
            .height(px(VIEWPORT.1))
    });
    harness.frame();
    (harness, value)
}

/// Clicks in the middle of the area, which focuses it, and settles.
fn focus(harness: &mut Harness) {
    harness.click(Point {
        x: 60.0,
        y: VIEWPORT.1 / 2.0,
    });
    harness.settle();
}

/// The absolute rectangle of the area node.
fn area_rect(harness: &mut Harness) -> Rect {
    let mut rect = None;
    harness.app().visit_nodes(|_depth, type_name, node_rect| {
        if type_name.rsplit("::").next() == Some("TextArea") {
            rect = Some(node_rect);
        }
    });
    rect.expect("the area lays out")
}

#[test]
fn enter_inserts_a_line_break_and_does_not_reach_a_parent() {
    let hits = Rc::new(Cell::new(0u32));
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let counted = Rc::clone(&hits);
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        smudge_core::widget::panel()
            .on_key(move |event| {
                if event.pressed {
                    counted.set(counted.get() + 1);
                }
                Handled::No
            })
            .child(
                text_area(bound.clone())
                    .width(px(VIEWPORT.0))
                    .height(px(VIEWPORT.1)),
            )
    });
    harness.frame();
    focus(&mut harness);

    harness.type_text("first");
    harness.press_key(Key::Enter);
    harness.type_text("second");

    assert_eq!(value.get(), "first\nsecond", "Enter inserts a line break");
    assert_eq!(
        hits.get(),
        0,
        "Enter is handled by the area and never reaches the parent"
    );

    harness.press_key(Key::Tab);
    assert_eq!(
        hits.get(),
        1,
        "a key the area does not take still bubbles, so the parent was \
         listening"
    );
}

#[test]
fn a_multiline_cut_never_deletes_text_on_a_deferred_copy_request() {
    struct DeferredCopy(Rc<Cell<u32>>);

    impl Clipboard for DeferredCopy {
        fn get(&mut self) -> Option<String> {
            None
        }

        fn set(&mut self, _: String) {
            self.0.set(self.0.get() + 1);
        }

        fn try_set_for_cut(&mut self, _: String) -> bool {
            false
        }
    }

    let (mut harness, value) = mounted("one");
    focus(&mut harness);
    harness.press_key(Key::End);
    harness.press_key(Key::Enter);
    harness.type_text("two");
    let command = command();
    harness.press_key_with(Key::Character("a".into()), command);
    let pending = Rc::new(Cell::new(0));
    harness
        .app()
        .set_clipboard(Box::new(DeferredCopy(pending.clone())));
    harness.event(InputEvent::Clipboard(ClipboardAction::Cut));
    assert_eq!(pending.get(), 0, "no deferred write was requested");
    assert_eq!(value.get(), "one\ntwo");

    harness.event(InputEvent::Clipboard(ClipboardAction::Copy));
    assert_eq!(pending.get(), 1, "copy can still request a deferred write");
    assert_eq!(value.get(), "one\ntwo");

    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.event(InputEvent::Clipboard(ClipboardAction::Cut));
    assert_eq!(clipboard.get().as_deref(), Some("one\ntwo"));
    assert_eq!(value.get(), "");
    harness.press_key_with(Key::Character("z".into()), command);
    assert_eq!(value.get(), "one\ntwo");
    harness.press_key_with(Key::Character("z".into()), command);
    assert_eq!(value.get(), "one");
}

#[test]
fn editing_across_lines_edits_the_value() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("ab");
    harness.press_key(Key::Enter);
    harness.type_text("cd");
    assert_eq!(value.get(), "ab\ncd");

    harness.press_key(Key::Backspace);
    assert_eq!(value.get(), "ab\nc", "backspace removes from the last line");

    harness.press_key(Key::Backspace);
    assert_eq!(
        value.get(),
        "ab\n",
        "a second backspace removes the last character of the empty line \
         above"
    );
}

#[test]
fn a_paste_keeps_its_line_breaks() {
    let (mut harness, value) = mounted("");
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    focus(&mut harness);

    clipboard.set(String::from("one\ntwo\r\nthree"));
    harness.press_key_with(Key::Character(String::from("v")), command());

    assert_eq!(
        value.get(),
        "one\ntwo\nthree",
        "a multi-line paste keeps every line break it carried, a carriage \
         return and line feed pair as one"
    );
}

#[test]
fn up_moves_to_the_line_above_and_down_bring_the_caret_back() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("aa");
    harness.press_key(Key::Enter);
    harness.type_text("aa");

    harness.press_key(Key::ArrowUp);
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "aaX\naa",
        "Up keeps the column, which the end of the first line holds"
    );

    harness.press_key(Key::ArrowDown);
    harness.type_text("Y");
    assert_eq!(
        value.get(),
        "aaX\naaY",
        "Down keeps the column, which is now the end of the second line"
    );
}

#[test]
fn up_at_the_first_line_and_down_at_the_last_line_stay() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("one");
    for _ in 0..3 {
        harness.press_key(Key::ArrowUp);
    }
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "Xone",
        "Up past the first line lands at the start of the text"
    );

    for _ in 0..3 {
        harness.press_key(Key::ArrowDown);
    }
    harness.type_text("!");
    assert_eq!(
        value.get(),
        "Xone!",
        "Down past the last line lands at the end of the text"
    );
}

#[test]
fn page_down_moves_a_page_of_lines() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    for line in 0..24 {
        harness.type_text(&format!("line{line}"));
        if line + 1 < 24 {
            harness.press_key(Key::Enter);
        }
    }
    harness.press_key_with(Key::Home, command());
    harness.settle();

    harness.press_key(Key::PageDown);
    harness.type_text("X");

    let text = value.get();
    let lines: Vec<&str> = text.split('\n').collect();
    let landing = lines
        .iter()
        .position(|line| line.starts_with('X'))
        .expect("the caret typed its X on one of the lines");
    assert!(
        (2..=6).contains(&landing),
        "Page Down moved the caret a page of lines down, which lands \
         between the second and the seventh line at this height, and it \
         landed on line {landing}"
    );
}

#[test]
fn the_caret_stays_visible_while_typing_past_the_height() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    for line in 0..12 {
        harness.type_text(&format!("row{line}"));
        harness.press_key(Key::Enter);
    }
    harness.settle();
    assert_eq!(
        value.get().matches('\n').count(),
        12,
        "every typed line break is in the value"
    );

    let blink = harness.advance(BLINK);
    assert_eq!(
        blink.damage.len(),
        1,
        "the blink damages one rectangle while the area is scrolled"
    );
    let caret = blink.damage[0];
    assert!(
        caret.y + caret.height <= VIEWPORT.1 as u32,
        "the caret of the last typed line scrolled into the area: {caret:?}"
    );
}

/// An area of `width` logical pixels holding a line that wraps when narrow,
/// with its caret at the end.
fn wrapped_area(width: f32) -> (Harness, RwSignal<f32>) {
    let signal = RwSignal::new(width);
    let bound = signal.clone();
    let mut harness = Harness::new(240.0, 100.0, 1.0, move || {
        smudge_core::widget::panel().child(
            text_area(RwSignal::new("alpha beta gamma delta   ".to_owned()))
                .width(move || px(bound.get()))
                .height(px(100.0))
                .padding(px(8.0))
                .background(Color::WHITE),
        )
    });
    harness.frame();
    focus(&mut harness);
    harness.press_key_with(Key::End, command());
    harness.settle();
    (harness, signal)
}

#[test]
fn a_width_change_moves_the_rewrapped_caret_on_the_resize_frame() {
    // The same area built at the wider width, with the same text and caret,
    // is what the resized frame has to match.
    let (expected, _) = wrapped_area(220.0);
    let (mut harness, width) = wrapped_area(90.0);

    width.set(220.0);
    harness.frame();
    harness.assert_matches(&expected);
    harness.assert_matches_full_repaint();
}

#[test]
fn an_area_measures_its_min_lines_floor() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        smudge_core::widget::panel()
            .column()
            .child(text_area(bound.clone()).width(px(VIEWPORT.0)).min_lines(4))
    });
    harness.frame();
    harness.settle();

    let line = TextStyle::default().size * TextStyle::default().line_height;
    let height = area_rect(&mut harness).height();
    assert!(
        (height - 4.0 * line).abs() < 0.5,
        "the area measures four lines tall: {height} against {}",
        4.0 * line
    );
}

#[test]
fn an_outside_write_replaces_the_text_and_moves_the_caret_to_the_end() {
    let (mut harness, value) = mounted("draft");
    focus(&mut harness);

    value.set(String::from("first\nsecond\n"));
    harness.settle();
    harness.type_text("third");
    assert_eq!(
        value.get(),
        "first\nsecond\nthird",
        "typing after an outside write continues at the new end"
    );
}

#[test]
fn up_and_down_keep_the_column_across_paragraphs() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("aaaaaa\nbb\naaaaaa");

    // From the end of the last line, two ups land at the end of the short
    // middle line and then at the end of the first, whose width the caret
    // remembers; two downs bring the caret back to the end of the last.
    editor.move_up();
    editor.move_up();
    editor.insert("X");
    assert_eq!(
        editor.text(),
        "aaaaaaX\nbb\naaaaaa",
        "Up keeps the column the first move remembered"
    );

    editor.move_down();
    editor.move_down();
    editor.insert("Y");
    assert_eq!(
        editor.text(),
        "aaaaaaX\nbb\naaaaaaY",
        "Down returns the caret to the end the column names"
    );
}

#[test]
fn moving_lines_jumps_several_lines_at_once() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("0\n1\n2\n3\n4\n5\n6\n7\n8\n9");

    editor.move_to_start();
    editor.move_lines(4);
    editor.insert("X");
    assert_eq!(
        editor.text(),
        "0\n1\n2\n3\nX4\n5\n6\n7\n8\n9",
        "a positive count moves down, keeping the column of the start"
    );

    editor.move_lines(-8);
    editor.insert("Y");
    assert_eq!(
        editor.text(),
        "Y0\n1\n2\n3\nX4\n5\n6\n7\n8\n9",
        "a count past the first line lands at the start of the text"
    );
}

#[test]
fn wrapping_at_a_width_makes_the_text_taller_than_one_line() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_wrap_width(Some(60.0));
    editor.set_text("word word word");

    let line = TextStyle::default().size * TextStyle::default().line_height;
    assert!(
        editor.layout_size().height > 2.0 * line,
        "three words do not fit one line at 60 logical pixels: {:?}",
        editor.layout_size()
    );
}

#[test]
fn shift_up_extends_the_selection_over_lines() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("first\nsecond");

    editor.move_to_end();
    editor.extend_up();
    assert_eq!(
        editor.selected_text(),
        Some(String::from("\nsecond")),
        "extending up selects from the caret back over the line break"
    );
}

/// The modifiers of the platform's command key.
fn command() -> Modifiers {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let meta = Modifiers {
        meta: true,
        ..Modifiers::default()
    };
    if control.command() { control } else { meta }
}

#[test]
fn home_and_end_move_within_the_line_and_command_reaches_the_text_ends() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("first");
    harness.press_key(Key::Enter);
    harness.type_text("second");

    harness.press_key(Key::Home);
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "first\nXsecond",
        "Home goes to the start of the caret's line"
    );

    harness.press_key(Key::ArrowUp);
    harness.press_key(Key::End);
    harness.type_text("Y");
    assert_eq!(
        value.get(),
        "firstY\nXsecond",
        "End goes to the end of the caret's line"
    );

    harness.press_key_with(Key::End, command());
    harness.type_text("Z");
    assert_eq!(
        value.get(),
        "firstY\nXsecondZ",
        "the command key with End goes to the end of the text"
    );

    harness.press_key_with(Key::Home, command());
    harness.type_text("W");
    assert_eq!(
        value.get(),
        "WfirstY\nXsecondZ",
        "the command key with Home goes to the start of the text"
    );
}

#[test]
fn shift_home_selects_to_the_start_of_the_line() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);

    harness.type_text("one");
    harness.press_key(Key::Enter);
    harness.type_text("two");
    harness.press_key_with(
        Key::Home,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "one\nX",
        "Shift and Home select the caret's line only"
    );
}

#[test]
fn home_and_end_stay_on_the_visual_line_of_a_wrapped_paragraph() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_wrap_width(Some(60.0));
    editor.set_text("word word word");

    // One word per visual line at this width: the caret goes to the second
    // line, then to its start and its end.
    editor.move_to_start();
    editor.move_down();
    editor.move_right();
    editor.move_to_line_start();
    editor.insert("X");
    assert_eq!(
        editor.text(),
        "word Xword word",
        "Home stops at the start of the wrapped line, not the paragraph"
    );

    editor.move_to_line_end();
    editor.insert("Y");
    assert_eq!(
        editor.text(),
        "word Xword Yword",
        "End stops at the end of the wrapped line, not the paragraph"
    );
}

#[test]
fn an_area_without_min_lines_is_one_line_tall() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        smudge_core::widget::panel()
            .column()
            .child(text_area(bound.clone()).width(px(VIEWPORT.0)))
    });
    harness.frame();
    harness.settle();

    let line = TextStyle::default().size * TextStyle::default().line_height;
    let height = area_rect(&mut harness).height();
    assert!(
        (height - line).abs() < 0.5,
        "the area measures one line tall by default: {height} against {line}"
    );
}

#[test]
fn a_carriage_return_line_feed_is_one_line_break() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value.clone());
    editor.set_style(&TextStyle::default());
    editor.set_text("a\r\nb\rc");

    assert_eq!(
        editor.text(),
        "a\nb\nc",
        "a pair and a lone carriage return each become one line feed"
    );
    assert_eq!(value.get(), "a\nb\nc", "the bound value follows the editor");
    let line = TextStyle::default().size * TextStyle::default().line_height;
    let height = editor.layout_size().height;
    assert!(
        (height - 3.0 * line).abs() < 0.5,
        "three lines show, with no empty line after a break: {height}"
    );

    editor.insert("\r\n");
    editor.paste("x\r\ny");
    assert_eq!(editor.text(), "a\nb\nc\nx\ny");
}

#[test]
fn a_paste_of_windows_line_breaks_shows_no_empty_lines() {
    let (mut harness, value) = mounted("");
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    focus(&mut harness);

    clipboard.set(String::from("one\r\ntwo"));
    harness.press_key_with(Key::Character(String::from("v")), command());
    assert_eq!(value.get(), "one\ntwo");

    harness.press_key(Key::ArrowUp);
    harness.type_text("X");
    assert_eq!(
        value.get(),
        "oneX\ntwo",
        "Up from the second line reaches the first, with no line between"
    );
}

#[test]
fn the_wheel_scrolls_the_text_without_moving_the_caret() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    for line in 0..12 {
        harness.type_text(&format!("row{line}"));
        harness.press_key(Key::Enter);
    }
    harness.settle();

    harness.move_to(Point { x: 60.0, y: 50.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -1000.0 },
    });
    harness.settle();

    // The first line is back at the top, so a click there lands on it.
    harness.click(Point { x: 100.0, y: 5.0 });
    harness.settle();
    harness.type_text("X");
    assert!(
        value.get().starts_with("row0X\n"),
        "the wheel scrolled back to the first line: {:?}",
        value.get()
    );
}

#[test]
fn an_empty_commit_ends_a_composition_and_is_inert_without_one() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    for line in 0..12 {
        harness.type_text(&format!("row{line}"));
        harness.press_key(Key::Enter);
    }
    harness.type_text("end");
    let text = value.get();
    let empty_commit = |harness: &mut Harness| {
        harness.event(InputEvent::ImeCommit {
            text: String::new(),
        });
        harness.settle();
    };
    let shown = |harness: &mut Harness| -> String {
        let nodes = harness.app().semantics_nodes();
        let area = nodes
            .iter()
            .find(|node| node.role == Role::MultilineTextInput)
            .expect("the area has a node");
        area.text_runs.iter().map(|run| run.text.as_str()).collect()
    };

    harness.event(InputEvent::ImePreedit {
        text: String::from("ka"),
        cursor: Some((2, 2)),
    });
    harness.settle();
    assert_eq!(shown(&mut harness), format!("{text}ka"));
    empty_commit(&mut harness);
    assert_eq!(shown(&mut harness), text);

    let command = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    empty_commit(&mut harness);
    harness.press_key_with(Key::Character("z".into()), command);
    assert_eq!(
        value.get(),
        text.strip_suffix("\nend").expect("the text ends in it"),
        "undo reverses the last typing"
    );
    harness.settle();

    harness.move_to(Point { x: 60.0, y: 50.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -1000.0 },
    });
    harness.settle();
    empty_commit(&mut harness);
    harness.click(Point { x: 100.0, y: 5.0 });
    harness.settle();
    harness.type_text("X");
    assert!(
        value.get().starts_with("row0X\n"),
        "the view stays where the wheel left it: {:?}",
        value.get()
    );
}

#[test]
fn enter_with_a_command_modifier_bubbles_and_inserts_nothing() {
    let hits = Rc::new(Cell::new(0u32));
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let counted = Rc::clone(&hits);
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        smudge_core::widget::panel()
            .on_key(move |event| {
                if event.pressed && event.key == Key::Enter {
                    counted.set(counted.get() + 1);
                }
                Handled::No
            })
            .child(
                text_area(bound.clone())
                    .width(px(VIEWPORT.0))
                    .height(px(VIEWPORT.1)),
            )
    });
    harness.frame();
    focus(&mut harness);
    harness.type_text("note");

    for modifiers in [
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
        Modifiers {
            meta: true,
            ..Modifiers::default()
        },
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
    ] {
        harness.press_key_with(Key::Enter, modifiers);
    }
    assert_eq!(value.get(), "note", "no line break was inserted");
    assert_eq!(hits.get(), 3, "every combination reached the parent");

    harness.press_key_with(
        Key::Enter,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(
        value.get(),
        "note\n",
        "Shift and Enter still break the line"
    );
    assert_eq!(hits.get(), 3);
}

#[test]
fn an_area_reports_a_multi_line_text_role() {
    let (mut harness, _value) = mounted("one\ntwo");
    harness.settle();
    let roles: Vec<Role> = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .map(|node| node.role)
        .collect();
    assert!(
        roles.contains(&Role::MultilineTextInput),
        "the area is announced as a multi-line field: {roles:?}"
    );
}

#[test]
fn a_caret_round_trip_ends_the_undo_group() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    for character in ["h", "e", "l", "l", "o"] {
        editor.insert(character);
    }
    editor.move_left();
    editor.move_right();
    editor.insert("x");

    editor.undo();
    assert_eq!(
        editor.text(),
        "hello",
        "the letter typed after the caret moved is a step of its own"
    );
}

#[test]
fn down_over_soft_wraps_keeps_the_column_across_lines_of_different_lengths() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("aaaaaa");
    let word = editor.layout_size().width;
    // Three visual lines of one word each: long, short, long.
    editor.set_wrap_width(Some(word + 2.0));
    editor.set_text("aaaaaa b aaaaaa");
    let line = TextStyle::default().size * TextStyle::default().line_height;
    assert!(
        (editor.layout_size().height - 3.0 * line).abs() < 0.5,
        "the text wraps to three lines at this width"
    );

    editor.move_to_start();
    for _ in 0..4 {
        editor.move_right();
    }
    let column = editor.cursor_geometry(1.0).expect("a caret").x0;

    editor.move_down();
    let short = editor.cursor_geometry(1.0).expect("a caret");
    assert!(
        short.x0 < column - 1.0 && short.y0 >= line - 0.5,
        "the short middle line pulls the caret left: {short:?} from {column}"
    );

    editor.move_down();
    let landed = editor.cursor_geometry(1.0).expect("a caret");
    assert!(
        (landed.x0 - column).abs() < 1.0 && landed.y0 >= 2.0 * line - 0.5,
        "the third line gets the first line's column back: {landed:?} \
         against {column}"
    );
}

#[test]
fn up_over_a_soft_wrap_lands_on_the_wrapped_line() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_wrap_width(Some(60.0));
    editor.set_text("word word word");

    editor.move_to_end();
    editor.move_up();
    editor.move_to_line_start();
    editor.insert("X");
    assert_eq!(
        editor.text(),
        "word Xword word",
        "Up from the last visual line lands on the middle one"
    );
}

#[test]
fn a_selected_empty_line_paints_a_highlight() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("a\n\nb");
    editor.select_all();

    let line = TextStyle::default().size * TextStyle::default().line_height;
    let rects = editor.selection_geometry();
    assert!(
        rects
            .iter()
            .any(|rect| rect.y0 >= line - 0.5 && rect.y1 <= 2.0 * line + 0.5 && rect.width() > 0.0),
        "the empty middle line shows as selected: {rects:?}"
    );
}

#[test]
fn a_width_change_wraps_again_to_the_same_lines() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_wrap_width(Some(60.0));
    editor.set_text("word word word\nword");
    let wrapped = editor.layout_size();

    editor.set_wrap_width(None);
    let unwrapped = editor.layout_size();
    assert!(unwrapped.height < wrapped.height);

    editor.set_wrap_width(Some(60.0));
    assert_eq!(
        editor.layout_size(),
        wrapped,
        "wrapping again at the first width gives the first lines back"
    );
}

#[test]
fn the_undo_history_keeps_a_bounded_number_of_bytes() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    let large = "x".repeat(1 << 20);
    editor.set_text(&large);

    for _ in 0..40 {
        editor.paste("y");
    }
    let mut undone = 0;
    loop {
        let before = editor.text();
        editor.undo();
        if editor.has_text(&before) {
            break;
        }
        undone += 1;
    }
    assert!(
        undone < 40,
        "forty steps over a 1 MB text do not all fit the history"
    );
    assert!(
        undone >= 4,
        "a few steps of a large text are kept: {undone}"
    );
}

#[test]
fn an_app_minimum_height_replaces_the_one_line_floor() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        // The fixed height is below one line, which the constructor's
        // floor would raise and the app's minimum does not.
        smudge_core::widget::panel().column().child(
            text_area(bound.clone())
                .width(px(VIEWPORT.0))
                .height(px(4.0))
                .min_height(px(4.0)),
        )
    });
    harness.frame();
    harness.settle();

    let height = area_rect(&mut harness).height();
    assert!(
        height < TextStyle::default().size,
        "the app's minimum replaces the floor the constructor set: {height}"
    );
}

/// The layout stamp of every paragraph of `editor`, top to bottom.
fn stamps(editor: &Editor) -> Vec<u64> {
    let mut stamps = Vec::new();
    editor.paragraphs(|paragraph| stamps.push(paragraph.stamp()));
    stamps
}

/// What a painter reads of an editor's geometry in one go.
#[derive(Debug, PartialEq)]
struct Geometry {
    size: Size,
    selection: Vec<Rect>,
    caret: Option<Rect>,
    ime: Rect,
    stamps: Vec<u64>,
}

fn geometry(editor: &Editor) -> Geometry {
    Geometry {
        size: editor.layout_size(),
        selection: editor.selection_geometry(),
        caret: editor.cursor_geometry(1.0),
        ime: editor.ime_area(),
        stamps: stamps(editor),
    }
}

#[test]
fn a_paragraph_visitor_reads_the_geometry_the_editor_reports_outside() {
    let editor = Editor::new(RwSignal::new(String::new()));
    editor.set_style(&TextStyle::default());
    editor.set_text("hello");
    let outside = editor.layout_size();
    let mut inside = Vec::new();
    editor.paragraphs(|_| inside.push(editor.layout_size()));
    assert_eq!(inside, [outside]);

    editor.set_wrap_width(Some(80.0));
    editor.set_text("one two three four five six\n\nseven eight nine ten\nend");
    editor.select_all();
    let visit = || {
        let mut visited = Vec::new();
        editor.paragraphs(|paragraph| {
            let nested = geometry(&editor);
            visited.push((
                paragraph.stamp(),
                paragraph.offset(),
                paragraph.size(),
                nested,
            ));
        });
        visited
    };
    let before = geometry(&editor);
    let first = visit();
    assert_eq!(
        first.iter().map(|entry| entry.0).collect::<Vec<_>>(),
        before.stamps,
        "every paragraph is visited once, in order"
    );
    assert!(first.iter().all(|entry| entry.3 == before));
    assert!(
        first
            .windows(2)
            .all(|pair| pair[1].1.y == pair[0].1.y + pair[0].2.height)
    );
    assert_eq!(visit(), first, "a second walk sees the same layouts");
    assert_eq!(geometry(&editor), before);

    editor.move_to_end();
    editor.insert(" of a much longer closing line");
    let edited = visit();
    let after = geometry(&editor);
    assert_eq!(after.stamps[..3], before.stamps[..3]);
    assert_ne!(after.stamps[3], before.stamps[3]);
    assert!(after.size.height > before.size.height);
    assert!(edited.iter().all(|entry| entry.3 == after));
}

#[test]
fn undo_and_redo_keep_the_layouts_of_paragraphs_they_did_not_touch() {
    let value = RwSignal::new(String::new());
    let editor = Editor::new(value);
    editor.set_style(&TextStyle::default());
    editor.set_text("one\ntwo\nthree");
    let before = stamps(&editor);

    editor.insert(" more");
    editor.undo();
    assert_eq!(editor.text(), "one\ntwo\nthree");
    let undone = stamps(&editor);
    assert_eq!(
        undone[..2],
        before[..2],
        "undo lays out again only the paragraph the step changed"
    );

    editor.redo();
    assert_eq!(editor.text(), "one\ntwo\nthree more");
    assert_eq!(
        stamps(&editor)[..2],
        before[..2],
        "redo lays out again only the paragraph the step changed"
    );
}

/// Mounts an area inside a panel that counts the wheel events reaching it,
/// and returns the harness, the area's signal and the count.
fn mounted_in_wheel_counter(initial: &str) -> (Harness, RwSignal<String>, Rc<Cell<u32>>) {
    let hits = Rc::new(Cell::new(0u32));
    let value = RwSignal::new(String::from(initial));
    let bound = value.clone();
    let counted = Rc::clone(&hits);
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        let counted = Rc::clone(&counted);
        smudge_core::widget::panel()
            .on_wheel(move |_| {
                counted.set(counted.get() + 1);
                Handled::Yes
            })
            .child(
                text_area(bound.clone())
                    .width(px(VIEWPORT.0))
                    .height(px(VIEWPORT.1)),
            )
    });
    harness.frame();
    harness.settle();
    (harness, value, hits)
}

#[test]
fn the_wheel_over_an_area_whose_text_fits_reaches_the_parent() {
    let (mut harness, _value, hits) = mounted_in_wheel_counter("short");
    harness.move_to(Point { x: 60.0, y: 50.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 40.0 },
    });
    assert_eq!(hits.get(), 1, "an area with nothing to scroll passes it on");
}

#[test]
fn the_wheel_past_an_area_s_scroll_limit_reaches_the_parent() {
    let lines: Vec<String> = (0..12).map(|line| format!("row{line}")).collect();
    let (mut harness, _value, hits) = mounted_in_wheel_counter(&lines.join("\n"));
    harness.move_to(Point { x: 60.0, y: 50.0 });

    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 40.0 },
    });
    assert_eq!(
        hits.get(),
        1,
        "the caret at the end scrolled the area to the bottom, so down passes on"
    );

    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    harness.settle();
    assert_eq!(hits.get(), 1, "the area scrolls up itself");

    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -1000.0 },
    });
    harness.settle();
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -40.0 },
    });
    assert_eq!(hits.get(), 2, "at the top, up passes on again");
}

#[test]
fn a_caret_blink_queues_no_accessibility_change() {
    let (mut harness, _value) = mounted("one\ntwo");
    focus(&mut harness);
    harness.settle();
    harness
        .app()
        .with_a11y_projection(|app, _| ((), Some(app.semantics_nodes())));

    harness.advance(BLINK);
    let changes = harness.app().take_a11y_changes();
    assert!(
        changes.changed.is_empty() && !changes.roots_changed && !changes.reset,
        "a blink changes nothing the accessibility tree shows: {:?}",
        changes.changed
    );
}

/// The height `text` wraps to at `width` in the default style.
fn wrapped_height(text: &str, width: f32) -> f32 {
    let reference = Editor::new(RwSignal::new(String::new()));
    reference.set_style(&TextStyle::default());
    reference.set_wrap_width(Some(width));
    reference.set_text(text);
    reference.layout_size().height
}

#[test]
fn an_area_without_a_height_grows_with_its_wrapped_text() {
    let paragraph = "word ".repeat(30);
    let text = [paragraph.trim_end(); 3].join("\n");
    let expected = wrapped_height(&text, VIEWPORT.0);
    let line = TextStyle::default().size * TextStyle::default().line_height;
    assert!(expected > 6.0 * line, "the paragraphs wrap: {expected}");

    let width = RwSignal::new(VIEWPORT.0);
    let value = RwSignal::new(text.clone());
    let (bound, sized) = (value.clone(), width.clone());
    let mut harness = Harness::new(VIEWPORT.0, 1200.0, 1.0, move || {
        let sized = sized.clone();
        smudge_core::widget::panel()
            .column()
            .child(text_area(bound.clone()).width(move || Length::px(sized.get())))
    });
    harness.frame();
    let height = area_rect(&mut harness).height();
    assert!(
        (height - expected).abs() < 0.5,
        "the first frame lays the area out as tall as its text: {height} \
         against {expected}"
    );
    harness.settle();
    let steady = harness.frame();
    assert!(!steady.layout_ran, "a grown area lays out no further");

    width.set(VIEWPORT.0 / 2.0);
    harness.frame();
    let narrow = wrapped_height(&text, VIEWPORT.0 / 2.0);
    let height = area_rect(&mut harness).height();
    assert!(
        (height - narrow).abs() < 0.5,
        "the frame of a width change wraps the text to the new width: \
         {height} against {narrow}"
    );

    width.set(VIEWPORT.0);
    harness.settle();
    focus(&mut harness);
    harness.settle();
    harness.press_key_with(Key::End, command());
    harness.press_key(Key::Enter);
    harness.frame();
    let grown = area_rect(&mut harness).height();
    assert!(
        (grown - (expected + line)).abs() < 0.5,
        "an edit that adds a line shows it in its frame: {grown} against {}",
        expected + line
    );
}

#[test]
fn an_area_with_a_height_keeps_it_and_scrolls() {
    let lines: Vec<String> = (0..12).map(|line| format!("row{line}")).collect();
    let (mut harness, _value) = mounted(&lines.join("\n"));
    harness.settle();
    assert_eq!(
        area_rect(&mut harness).height(),
        VIEWPORT.1,
        "an explicit height wins over the text's"
    );
}

#[test]
fn an_area_paints_its_own_background_and_border() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        smudge_core::widget::panel().child(
            text_area(bound.clone())
                .width(px(200.0))
                .min_lines(2)
                .background(smudge_core::geometry::Color::rgb(30, 31, 36))
                .border(1.0)
                .border_color(smudge_core::geometry::Color::rgb(70, 74, 88)),
        )
    });
    harness.frame();
    harness.settle();

    let output = harness.app().frame();
    let mut background = false;
    let mut border = false;
    for item in output.list.items() {
        match item {
            smudge_core::paint::DisplayItem::Op(smudge_core::paint::PaintOp::FillRect {
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) => {
                background |= *color == smudge_core::geometry::Color::rgb(30, 31, 36);
            }
            smudge_core::paint::DisplayItem::Op(smudge_core::paint::PaintOp::StrokeRect {
                brush: smudge_core::brush::Brush::Solid(color),
                width,
                ..
            }) => {
                border |= *color == smudge_core::geometry::Color::rgb(70, 74, 88) && *width == 1.0;
            }
            _ => {}
        }
    }
    assert!(background, "the area painted no background");
    assert!(border, "the area painted no border");
}

#[test]
fn scrolled_selected_text_never_covers_the_border() {
    let border = smudge_core::geometry::Color::rgb(200, 30, 30);
    let value = RwSignal::new(vec!["WWWWWWWWWWWWWWWWWWWWWWWWWWWWWW"; 20].join("\n"));
    let bound = value.clone();
    let mut harness = Harness::new(VIEWPORT.0, VIEWPORT.1, 1.0, move || {
        smudge_core::widget::panel().padding(px(10.0)).child(
            text_area(bound.clone())
                .width(px(120.0))
                .height(px(60.0))
                .background(smudge_core::geometry::Color::rgb(30, 31, 36))
                .border(1.0)
                .border_color(border),
        )
    });
    harness.frame();
    harness.click(Point { x: 60.0, y: 40.0 });
    harness.press_key(Key::PageDown);
    harness.press_key(Key::PageDown);
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.settle();
    harness.assert_matches_full_repaint();

    let (left, top, right, bottom) = (10, 10, 130, 70);
    for y in 0..VIEWPORT.1 as u32 {
        for x in 0..VIEWPORT.0 as u32 {
            let inside = (left..right).contains(&x) && (top..bottom).contains(&y);
            let ring = inside && (x == left || x == right - 1 || y == top || y == bottom - 1);
            let pixel = harness.pixel(x, y).expect("the pixel lies on the surface");
            if !inside {
                assert_eq!(pixel, [255; 4], "text drew outside the area at {x}, {y}");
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
    use smudge_core::paint::{DisplayItem, PaintOp};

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
fn only_the_focused_area_shows_its_selection() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        smudge_core::widget::panel()
            .column()
            .child(
                text_area(RwSignal::new(String::from("first\narea")))
                    .width(px(200.0))
                    .height(px(64.0)),
            )
            .child(
                text_area(RwSignal::new(String::from("second\narea")))
                    .width(px(200.0))
                    .height(px(64.0)),
            )
    });
    harness.frame();
    let select_all = |harness: &mut Harness| {
        harness.press_key_with(Key::Character(String::from("a")), command());
    };

    harness.click(Point { x: 30.0, y: 10.0 });
    select_all(&mut harness);
    let rows = selection_rows(&mut harness);
    assert!(
        !rows.is_empty() && rows.iter().all(|&y| y < 64.0),
        "{rows:?}"
    );

    harness.click(Point { x: 30.0, y: 74.0 });
    assert_eq!(
        selection_rows(&mut harness),
        Vec::<f32>::new(),
        "the area that lost the focus hides its selection"
    );

    select_all(&mut harness);
    let rows = selection_rows(&mut harness);
    assert!(
        !rows.is_empty() && rows.iter().all(|&y| y >= 64.0),
        "{rows:?}"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn the_window_leaving_and_coming_back_keeps_a_wheel_scroll() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    for line in 0..12 {
        harness.type_text(&format!("row{line}"));
        harness.press_key(Key::Enter);
    }
    harness.settle();

    harness.move_to(Point { x: 60.0, y: 50.0 });
    harness.event(InputEvent::WindowFocus(false));
    harness.settle();
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -1000.0 },
    });
    harness.settle();
    harness.event(InputEvent::WindowFocus(true));
    harness.settle();

    harness.click(Point { x: 100.0, y: 5.0 });
    harness.settle();
    harness.type_text("X");
    assert!(
        value.get().starts_with("row0X\n"),
        "the view stayed on the first line: {:?}",
        value.get()
    );
}

#[test]
fn the_window_losing_the_focus_after_a_wheel_scroll_keeps_it() {
    let (mut harness, value) = mounted("");
    focus(&mut harness);
    for line in 0..12 {
        harness.type_text(&format!("row{line}"));
        harness.press_key(Key::Enter);
    }
    harness.settle();

    harness.move_to(Point { x: 60.0, y: 50.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -1000.0 },
    });
    harness.settle();
    harness.event(InputEvent::WindowFocus(false));
    harness.settle();
    harness.event(InputEvent::WindowFocus(true));
    harness.settle();

    harness.click(Point { x: 100.0, y: 5.0 });
    harness.settle();
    harness.type_text("X");
    assert!(
        value.get().starts_with("row0X\n"),
        "the view stayed on the first line: {:?}",
        value.get()
    );
}

#[test]
fn tab_into_an_area_the_wheel_scrolled_reveals_the_caret() {
    use smudge_core::paint::{DisplayItem, PaintOp};

    let value = RwSignal::new(String::new());
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        smudge_core::widget::panel()
            .column()
            .child(
                smudge_core::widget::panel()
                    .width(px(200.0))
                    .height(px(20.0))
                    .focusable(),
            )
            .child(text_area(value.clone()).width(px(200.0)).height(px(100.0)))
    });
    harness.frame();
    harness.click(Point { x: 60.0, y: 70.0 });
    for line in 0..12 {
        harness.type_text(&format!("row{line}"));
        harness.press_key(Key::Enter);
    }
    harness.settle();

    harness.press_key_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.move_to(Point { x: 60.0, y: 70.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -1000.0 },
    });
    harness.settle();

    harness.press_key(Key::Tab);
    harness.settle();
    let output = harness.app().frame();
    let caret = output.list.items().iter().find_map(|item| match item {
        DisplayItem::Op(PaintOp::FillRect { rect, .. }) if rect.width() == 1.0 => Some(*rect),
        _ => None,
    });
    let caret = caret.expect("the focused area paints its caret");
    let area = area_rect(&mut harness);
    let middle = (caret.y0 + caret.y1) / 2.0;
    assert!(
        middle > area.y0 && middle < area.y1,
        "the caret {caret:?} shows inside the area {area:?}"
    );
}

/// The projected node of the area.
fn area_node(harness: &mut Harness) -> smudge_core::semantics::SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::MultilineTextInput)
        .expect("the area projects")
}

#[test]
fn an_area_reports_its_lines_and_where_its_caret_is() {
    let (mut harness, _value) = mounted("one\ntwo");
    focus(&mut harness);
    harness.press_key_with(Key::End, command());
    harness.settle();
    let node = area_node(&mut harness);
    let joined: String = node.text_runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(joined, "one\ntwo");
    let caret = node.text_selection.expect("the area reports its caret");
    assert_eq!((caret.anchor.byte, caret.focus.byte), (7, 7));

    harness.app().take_a11y_changes();
    harness.press_key_with(
        Key::ArrowLeft,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let changes = harness.app().take_a11y_changes();
    assert!(
        changes.reset || changes.changed.contains(&node.id),
        "a move of the caret reaches a reader"
    );
    let moved = area_node(&mut harness)
        .text_selection
        .expect("the area reports its selection");
    assert_eq!((moved.anchor.byte, moved.focus.byte), (7, 6));
}

#[test]
fn a_visible_blink_draws_the_rewrapped_area_caret_on_the_first_frame() {
    let (expected, _) = wrapped_area(220.0);
    let (mut harness, width) = wrapped_area(90.0);
    harness.advance(BLINK);
    width.set(220.0);
    harness.advance(BLINK);
    harness.assert_matches(&expected);
    harness.assert_matches_full_repaint();
}

/// An area whose first line holds the caret and that a finger scrolled.
fn panned() -> (Harness, RwSignal<String>) {
    let lines: Vec<String> = (0..40).map(|line| format!("row{line}")).collect();
    let (mut harness, value) = mounted(&lines.join("\n"));
    focus(&mut harness);
    harness.press_key_with(Key::Home, command());
    harness.settle();
    harness.touch_down(1, Point { x: 60.0, y: 90.0 });
    harness.touch_move(1, Point { x: 60.0, y: 10.0 });
    harness.touch_cancel(1);
    harness.settle();
    (harness, value)
}

#[test]
fn a_finger_scrolls_the_text_without_moving_the_caret() {
    let (mut harness, value) = panned();
    harness.type_text("X");
    assert!(value.get().starts_with("Xrow0\nrow1"), "{:?}", value.get());

    let (mut harness, value) = panned();
    harness.click(Point { x: 190.0, y: 5.0 });
    harness.type_text("X");
    let text = value.get();
    assert!(
        text.contains('X') && !text.lines().next().is_some_and(|line| line.contains('X')),
        "a click lands further down: {text:?}"
    );
}

#[test]
fn an_area_lets_go_of_a_finger_that_was_taken_away() {
    let (mut harness, value) = mounted("foo bar");
    let point = Point { x: 1.0, y: 8.0 };
    harness.touch_down(1, point);
    harness.touch_cancel(1);
    harness.move_to(point);
    harness.move_to(Point { x: 190.0, y: 8.0 });
    harness.type_text("X");
    assert!(value.get().contains("foo bar"), "{:?}", value.get());
}

#[test]
fn a_long_press_in_an_area_that_scrolls_selects_the_word() {
    let lines: Vec<String> = (0..40).map(|line| format!("row{line}")).collect();
    let (mut harness, value) = mounted(&lines.join("\n"));
    let point = Point { x: 10.0, y: 8.0 };
    harness.touch_down(1, point);
    harness.advance(Duration::from_millis(500));
    harness.touch_up(1, point);
    harness.type_text("X");
    let text = value.get();
    assert_eq!(text.lines().count(), 40);
    assert!(
        text.lines().any(|line| line == "X"),
        "a whole word was replaced: {text:?}"
    );
}
