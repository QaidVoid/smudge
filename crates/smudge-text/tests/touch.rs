//! Selecting by touch in the real fields: taps, double taps, long presses and
//! the drags after them, and the handles under the caret and the selection.

use std::time::Duration;

use smudge_core::clipboard::MemoryClipboard;
use smudge_core::editor::EditorEdit;
use smudge_core::element::{Element, IntoElement, Layer, Placement};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{
    ClipboardAction, Handled, ImePurpose, InputEvent, Key, Modifiers, Pointer, PointerButton,
    PointerId, TextTouch,
};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{WritingDirection, px};
use smudge_core::widget::panel;
use smudge_core::window::Haptic;
use smudge_test::Harness;
use smudge_text::{
    CaretRange, Editor, TextAreaExt, TextInput, TextInputExt, TextStyle, select_all_by_touch,
    text_area, text_input,
};
use web_time::Instant;

const LONG: Duration = Duration::from_millis(500);
const TICK: Duration = Duration::from_millis(16);

/// The window, and where the field lies in it.
const WINDOW: (f32, f32) = (300.0, 220.0);
const FIELD: Rect = Rect {
    x0: 40.0,
    y0: 40.0,
    x1: 240.0,
    y1: 120.0,
};

/// Latin text, a right-to-left run inside it, Chinese without spaces and an
/// emoji of several characters.
const TEXTS: [&str; 4] = [
    "hello brave new world",
    "abc \u{5d9}\u{5dc}\u{5d3} \u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} d",
    "\u{4f60}\u{597d}\u{4e16}\u{754c}\u{6b22}\u{8fce}",
    "go \u{1f44d}\u{1f3fd} now and on",
];

/// A field in a window, and an editor of the same text that tells where each
/// character lies.
struct Field {
    harness: Harness,
    value: RwSignal<String>,
    model: Editor,
    area: bool,
}

impl Field {
    fn new(area: bool, text: &str) -> Field {
        let value = RwSignal::new(String::from(text));
        let bound = value.clone();
        let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
            let field = if area {
                text_area(bound.clone())
                    .width(px(FIELD.width()))
                    .height(px(FIELD.height()))
                    .into_any()
            } else {
                text_input(bound.clone())
                    .width(px(FIELD.width()))
                    .height(px(FIELD.height()))
                    .into_any()
            };
            panel().padding(px(FIELD.x0)).child(field)
        });
        harness.settle();
        Field {
            harness,
            value,
            model: model(area, text),
            area,
        }
    }

    /// A field with more text than it shows, scrolled to its start.
    fn long(area: bool, text: &str) -> Field {
        let mut field = Field::new(area, text);
        field.harness.click(Point { x: 140.0, y: 80.0 });
        let modifiers = Modifiers {
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        };
        field.harness.press_key_with(Key::Home, modifiers);
        field.harness.settle();
        field
    }

    /// The middle of the caret before `byte`, in the window, while nothing is
    /// scrolled.
    fn at(&self, byte: usize) -> Point {
        self.model.set_caret_range(CaretRange::at(byte));
        let caret = self.model.cursor_geometry(0.0).expect("a caret");
        let down = if self.area {
            0.0
        } else {
            (FIELD.height() - self.model.layout_size().height) * 0.5
        };
        Point {
            x: FIELD.x0 + caret.x0,
            y: FIELD.y0 + down + (caret.y0 + caret.y1) * 0.5,
        }
    }

    /// The word that a mouse selects at `point`.
    fn word(&self, point: Point) -> (usize, usize) {
        let y = if self.area { point.y - FIELD.y0 } else { 5.0 };
        self.model.select_word_at_point(point.x - FIELD.x0, y);
        let range = self.model.selection();
        (range.start, range.end)
    }

    fn down(&mut self, point: Point) {
        self.harness.touch_down(1, point);
        self.harness.settle();
    }

    fn go(&mut self, point: Point) {
        self.harness.touch_move(1, point);
        self.harness.settle();
    }

    fn up(&mut self, point: Point) {
        self.harness.touch_up(1, point);
        self.harness.settle();
    }

    fn tap(&mut self, point: Point) {
        self.down(point);
        self.up(point);
    }

    /// Taps at `point` with a finger that the device saw at `time`.
    fn tap_at(&mut self, point: Point, time: Instant) {
        let pointer = Pointer::touch(PointerId(1)).with_time(time);
        let button = PointerButton::Primary;
        self.harness.event(InputEvent::PointerDown {
            position: point,
            button,
            pointer,
        });
        self.harness.event(InputEvent::PointerUp {
            position: point,
            button,
            pointer,
        });
        self.harness.settle();
    }

    fn long_press(&mut self, point: Point) {
        self.down(point);
        self.harness.advance(LONG);
        self.harness.settle();
    }

    /// Lets enough time pass for the next tap to be a first one.
    fn wait(&mut self) {
        self.harness.advance(Duration::from_millis(400));
    }

    fn selection(&mut self) -> (usize, usize) {
        selection(&mut self.harness)
    }

    fn handles(&mut self) -> Vec<Rect> {
        handles(&mut self.harness)
    }

    fn touch(&mut self) -> TextTouch {
        self.harness.app().text_touch()
    }

    /// Changes the selection or the marked text as a keyboard does.
    fn keyboard(&mut self, change: impl FnOnce(&mut EditorEdit)) {
        let app = self.harness.app();
        let key = app.editor_key(app.root_surface()).expect("the focus");
        let mut edit = app.focused_editor(key).expect("an editor").span().edit();
        change(&mut edit);
        self.harness.event(InputEvent::ImeEdit { key, edit });
        self.harness.settle();
    }
}

fn model(area: bool, text: &str) -> Editor {
    let model = Editor::new(RwSignal::new(String::new()));
    model.set_style(&TextStyle::default());
    model.set_text(text);
    model.set_wrap_width(area.then_some(FIELD.width()));
    model
}

/// The selected bytes in the only text field of the app, in text order.
fn selection(harness: &mut Harness) -> (usize, usize) {
    let nodes = harness.app().semantics_nodes();
    let selection = nodes
        .iter()
        .find_map(|node| node.text_selection)
        .expect("a text field");
    let (anchor, focus) = (selection.anchor.byte, selection.focus.byte);
    (anchor.min(focus), anchor.max(focus))
}

/// The boxes of the handles that show, from left to right.
fn handles(harness: &mut Harness) -> Vec<Rect> {
    let mut boxes = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.ends_with("Knob") && !rect.is_empty() {
            boxes.push(rect);
        }
    });
    boxes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    boxes
}

/// Where a handle touches the text.
fn tip(handle: Rect) -> Point {
    Point {
        x: (handle.x0 + handle.x1) * 0.5,
        y: handle.y0,
    }
}

/// Where a finger grabs the handle that hangs to the left or to the right of
/// its tip.
fn grip(handle: Rect, right: bool) -> Point {
    let tip = tip(handle);
    Point {
        x: (tip.x + if right { 10.0 } else { -10.0 }).clamp(1.0, WINDOW.0 - 1.0),
        y: tip.y + 12.0,
    }
}

fn moved(point: Point, x: f32, y: f32) -> Point {
    Point {
        x: point.x + x,
        y: point.y + y,
    }
}

/// Runs `check` on a one-line field and on a text area with each of the texts.
fn everywhere(check: impl Fn(Field, &str)) {
    for area in [false, true] {
        for text in TEXTS {
            check(Field::new(area, text), text);
        }
    }
}

/// The byte after the first character of a word, counted from 0. Chinese has
/// no spaces, so there it lies in the second word.
fn inside_word(text: &str, word: usize) -> usize {
    let start = match text.match_indices(' ').nth(word - 1) {
        Some((space, _)) => space + 1,
        None => 6,
    };
    start + text[start..].chars().next().map_or(0, char::len_utf8)
}

#[test]
fn a_tap_places_the_caret_with_a_handle_for_four_seconds() {
    everywhere(|mut field, text| {
        let point = field.at(text.chars().next().expect("text").len_utf8());
        let expected = {
            let first = text.chars().next().expect("text").len_utf8();
            (first, first)
        };
        field.down(point);
        assert!(field.handles().is_empty(), "nothing shows before the lift");
        field.up(point);
        assert_eq!(field.selection(), expected, "{text}");
        let [handle] = field.handles()[..] else {
            panic!("one handle shows: {:?}", field.handles());
        };
        assert!(
            (tip(handle).x - point.x).abs() < 1.0,
            "{handle:?} {point:?}"
        );
        assert!(tip(handle).y > point.y, "it hangs below the line");

        field.harness.advance(Duration::from_millis(3900));
        assert_eq!(field.handles().len(), 1);
        field.harness.advance(Duration::from_millis(200));
        field.harness.settle();
        assert!(field.handles().is_empty(), "{text}");
        assert_eq!(field.selection(), expected);
    });
}

#[test]
fn a_tap_in_an_empty_field_shows_no_handle() {
    for area in [false, true] {
        let mut field = Field::new(area, "");
        field.tap(Point { x: 60.0, y: 50.0 });
        assert!(field.handles().is_empty());
        field.harness.type_text("a");
        assert_eq!(field.value.get(), "a");
    }
}

#[test]
fn a_finger_feels_a_long_press_in_a_field_once_and_a_double_tap_not() {
    for area in [false, true] {
        for text in ["one two", ""] {
            let mut field = Field::new(area, text);
            let point = Point { x: 50.0, y: 50.0 };
            field.long_press(point);
            let felt = field.harness.app().take_haptic();
            assert_eq!(felt, Some(Haptic::LongPress), "{area} {text}");
            field.go(moved(point, 30.0, 0.0));
            field.up(moved(point, 30.0, 0.0));
            field.wait();
            field.tap(point);
            field.tap(point);
            assert_eq!(field.harness.app().take_haptic(), None, "{area} {text}");
        }
    }
}

#[test]
fn a_finger_stays_one_in_a_field_whose_buttons_the_app_hears() {
    for area in [false, true] {
        let mut own = Field::new(area, TEXTS[0]);
        let bound = own.value.clone();
        own.harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
            let (width, height) = (px(FIELD.width()), px(FIELD.height()));
            let field = if area {
                text_area(bound.clone())
                    .width(width)
                    .height(height)
                    .on_button_down(|_| Handled::No)
                    .into_any()
            } else {
                text_input(bound.clone())
                    .width(width)
                    .height(height)
                    .on_button_down(|_| Handled::No)
                    .into_any()
            };
            panel().padding(px(FIELD.x0)).child(field)
        });
        own.harness.settle();
        for mut field in [Field::new(area, TEXTS[0]), own] {
            let (from, to) = (field.at(1), field.at(4));
            field.down(from);
            field.go(to);
            field.up(to);
            let (start, end) = field.selection();
            assert_eq!(start, end, "a drag of a finger selects nothing");
            field.wait();
            field.tap(from);
            assert_eq!(field.selection(), (1, 1));
            assert_eq!(field.handles().len(), 1, "a tap leaves a handle");
        }
    }
}

#[test]
fn a_tap_inside_a_selection_ends_it() {
    everywhere(|mut field, text| {
        let point = field.at(inside_word(text, 1));
        field.long_press(point);
        field.up(point);
        let (start, end) = field.selection();
        assert!(start < end);
        field.wait();
        field.tap(point);
        let (start, end) = field.selection();
        assert_eq!(start, end, "{text}");
        assert_eq!(field.handles().len(), 1);
    });
}

#[test]
fn a_double_tap_selects_the_word_at_the_second_press() {
    everywhere(|mut field, text| {
        let point = moved(field.at(inside_word(text, 1)), 1.0, 0.0);
        let word = field.word(point);
        field.tap(point);
        field.down(moved(point, 1.0, 1.0));
        assert_eq!(field.selection(), word, "{text}");
        assert_eq!(field.handles().len(), 2);
        field.harness.advance(LONG);
        field.up(point);
        assert_eq!(field.selection(), word, "the lift changes nothing");
    });
}

#[test]
fn two_taps_far_apart_in_time_or_place_select_nothing() {
    let mut field = Field::new(false, "hello brave new world");
    let point = field.at(8);
    field.tap(point);
    field.harness.advance(Duration::from_millis(301));
    field.tap(point);
    let (start, end) = field.selection();
    assert_eq!(start, end, "too late");
    field.wait();
    field.tap(point);
    field.tap(moved(point, 101.0, 0.0));
    let (start, end) = field.selection();
    assert_eq!(start, end, "too far away");
    field.wait();
    for _ in 0..3 {
        field.tap(point);
    }
    let (start, end) = field.selection();
    assert_eq!(start, end, "the third tap is a first one again");
}

#[test]
fn a_long_press_selects_the_word_with_a_handle_at_each_end() {
    everywhere(|mut field, text| {
        let point = moved(field.at(inside_word(text, 1)), 1.0, 0.0);
        let word = field.word(point);
        field.long_press(point);
        assert_eq!(field.selection(), word, "{text}");
        field.up(point);
        assert_eq!(field.selection(), word, "{text}");
        assert_eq!(field.handles().len(), 2);
        field.harness.advance(Duration::from_secs(10));
        assert_eq!(field.handles().len(), 2, "they stay with a selection");
    });
}

#[test]
fn a_long_press_beside_the_text_places_the_caret() {
    everywhere(|mut field, text| {
        let end = field.at(text.len());
        let beside = Point {
            x: FIELD.x1 - 30.0,
            ..end
        };
        assert!(beside.x > end.x + 5.0, "{text}");
        field.long_press(beside);
        assert_eq!(field.selection(), (text.len(), text.len()), "{text}");
        assert_eq!(field.handles().len(), 1);
        let first = text.chars().next().expect("text").len_utf8();
        let second = field.at(first);
        field.go(second);
        field.up(second);
        assert_eq!(field.selection(), (first, first), "the drag moves it");
    });
}

#[test]
fn a_drag_after_either_grows_by_words_and_keeps_the_first() {
    everywhere(|mut field, text| {
        for double in [false, true] {
            field.wait();
            let point = moved(field.at(inside_word(text, 1)), 1.0, 0.0);
            let word = field.word(point);
            if double {
                field.tap(point);
                field.down(point);
            } else {
                field.long_press(point);
            }
            let (left, right) = (field.at(0), field.at(text.len()));
            field.go(moved(left, 1.0, 0.0));
            let (start, end) = field.selection();
            assert!(start == 0 && end >= word.1, "{text}: {start}..{end}");
            field.go(point);
            assert_eq!(field.selection(), word, "{text}");
            field.go(moved(right, -1.0, 0.0));
            let (start, end) = field.selection();
            assert!(
                start <= word.0 && end == text.len(),
                "{text}: {start}..{end}"
            );
            field.go(moved(left, 1.0, 0.0));
            let (start, end) = field.selection();
            assert!(start == 0 && end >= word.1, "{text}: {start}..{end}");
            field.up(left);
            assert_eq!(field.selection(), (start, end));
        }
    });
}

#[test]
fn a_handle_takes_whole_words_out_and_single_characters_back() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave new world");
        let point = field.at(8);
        field.long_press(point);
        field.up(point);
        assert_eq!(field.selection(), (6, 11));
        let end = field.handles()[1];
        assert_eq!(tip(end).x.round(), field.at(11).x.round());
        let finger = grip(end, true);
        let to = |field: &Field, byte: usize| moved(finger, field.at(byte).x - field.at(11).x, 0.0);
        field.down(finger);
        let before_middle = to(&field, 17);
        field.go(before_middle);
        assert_eq!(field.selection(), (6, 16), "the end of the word before");
        let past_middle = to(&field, 19);
        field.go(past_middle);
        assert_eq!(field.selection(), (6, 21), "the whole word");
        field.go(moved(past_middle, -8.0, 0.0));
        let (_, back) = field.selection();
        assert!((18..21).contains(&back), "it shrinks by characters: {back}");
        let inside = to(&field, 9);
        field.go(inside);
        assert_eq!(field.selection(), (6, 9));
        field.up(inside);
        assert_eq!(field.selection(), (6, 9));

        let start = field.handles()[0];
        let finger = grip(start, false);
        field.down(finger);
        let out = moved(finger, field.at(1).x - field.at(6).x, 0.0);
        field.go(out);
        assert_eq!(field.selection(), (0, 9), "the start takes a word too");
        field.up(out);
    }
}

/// Only `complex-scripts` finds the words of a text without spaces.
#[test]
fn a_handle_grows_by_words_and_shrinks_by_characters_in_every_script() {
    everywhere(|mut field, text| {
        if !cfg!(feature = "complex-scripts") && !text.contains(' ') {
            return;
        }
        let point = moved(field.at(inside_word(text, 1)), 1.0, 0.0);
        let (first, last) = field.word(point);
        let next = last + usize::from(text[last..].starts_with(' '));
        let steps: Vec<usize> = text[next..]
            .char_indices()
            .map(|(at, _)| next + at)
            .collect();
        let inside = moved(field.at(steps[1]), 1.0, 0.0);
        let (_, end) = field.word(inside);
        let almost = *steps.iter().rfind(|at| **at < end).expect("a character");

        field.long_press(point);
        field.up(point);
        assert_eq!(field.selection(), (first, last), "{text}");
        let left = text[first..].starts_with('\u{5d9}');
        let handle = field.handles()[usize::from(!left)];
        let finger = grip(handle, !left);
        let to = |x: f32| moved(finger, x - tip(handle).x, 0.0);
        field.down(finger);
        let (start, stop) = (field.at(next).x, field.at(end).x);
        let past_middle = (start + stop) * 0.5 + (stop - start).signum() * 0.6;
        let nearest = (field.at(almost).x - past_middle).abs();
        assert!(
            nearest < (stop - past_middle).abs(),
            "{text}: nearer a letter"
        );
        field.go(to(past_middle));
        assert_eq!(field.selection(), (first, end), "{text}: the whole word");
        let ahead = stop - past_middle;
        let back = to(field.at(steps[1]).x - ahead);
        field.go(back);
        assert_eq!(
            field.selection(),
            (first, steps[1]),
            "{text}: one character"
        );
        field.up(back);
    });
}

#[test]
fn a_handle_stops_one_character_before_the_other() {
    everywhere(|mut field, text| {
        let point = moved(field.at(inside_word(text, 2)), 1.0, 0.0);
        let (first, last) = field.word(point);
        let characters: Vec<usize> = text
            .char_indices()
            .map(|(at, _)| at)
            .filter(|at| (first..last).contains(at))
            .collect();
        for right in [true, false] {
            field.wait();
            field.long_press(point);
            field.up(point);
            assert_eq!(field.selection(), (first, last));
            let ends = field.handles();
            let finger = grip(ends[usize::from(right)], right);
            field.down(finger);
            let across = tip(ends[usize::from(!right)]).x - tip(ends[usize::from(right)]).x;
            let past = moved(finger, across + across.signum() * 3.0, 0.0);
            field.go(past);
            let (start, end) = field.selection();
            assert!(start == first || end == last, "{text}: {start}..{end}");
            assert!(end > start, "{text}: something stays selected");
            assert!(
                characters.len() < 3 || end - start < last - first,
                "{text}: {start}..{end} of {first}..{last}"
            );
            field.go(finger);
            field.up(finger);
            assert_eq!(field.selection(), (first, last), "{text}: and back");
        }
    });
}

#[test]
fn a_handle_over_a_wrapped_line_and_back_restores_the_selection() {
    let text = "hello brave new world and all the other words of it";
    let mut field = Field::long(true, text);
    let point = field.at(8);
    field.long_press(point);
    field.up(point);
    let finger = grip(field.handles()[1], true);
    field.down(finger);
    let line = field.at(text.len()).y - field.at(0).y;
    assert!(line > 10.0, "the text wraps");
    field.go(moved(finger, 0.0, line * 0.9));
    assert_eq!(
        field.selection(),
        (6, 11),
        "barely on the next line it waits"
    );
    field.go(moved(finger, 0.0, line * 1.4));
    let (start, end) = field.selection();
    assert!(start == 6 && end > 20, "{start}..{end}");
    field.go(finger);
    assert_eq!(field.selection(), (6, 11));
    field.up(finger);
}

#[test]
fn the_text_stays_above_a_finger_that_grabs_a_handle_high() {
    let text = "hello brave new world and all the other words of it, to the very end";
    let mut field = Field::long(true, text);
    let point = field.at(2);
    field.tap(point);
    field.wait();
    let handle = tip(field.handles()[0]);
    let finger = moved(handle, 0.0, 2.0);
    field.down(finger);
    let line = field.at(text.len()).y - point.y;
    field.go(moved(finger, 0.0, 22.0));
    assert_eq!(
        field.selection(),
        (2, 2),
        "the finger moves off the text first"
    );
    field.go(moved(finger, 0.0, 22.0 + line));
    let (caret, _) = field.selection();
    let place = field.at(caret);
    assert!(caret > 20, "{caret}");
    assert!(
        finger.y + 22.0 + line - place.y > 25.0,
        "the finger is below it"
    );
    field.up(finger);
}

#[test]
fn the_handle_of_the_caret_moves_it_by_characters() {
    everywhere(|mut field, text| {
        let start = field.at(0);
        field.tap(start);
        field.wait();
        let finger = moved(tip(field.handles()[0]), 0.0, 14.0);
        field.down(finger);
        field.harness.advance(Duration::from_secs(5));
        assert_eq!(field.handles().len(), 1, "it stays while it is held");
        let second = text.chars().next().expect("text").len_utf8();
        let to = moved(finger, field.at(second).x - start.x, 0.0);
        field.go(to);
        assert_eq!(field.selection(), (second, second), "{text}");
        field.up(to);
        field.harness.advance(Duration::from_millis(4100));
        field.harness.settle();
        assert!(field.handles().is_empty());
    });
}

#[test]
fn a_password_is_selected_as_a_whole() {
    for double in [false, true] {
        let value = RwSignal::new(String::from("se cret"));
        let bound = value.clone();
        let mut harness = Harness::new(200.0, 60.0, 1.0, move || {
            text_input(bound.clone())
                .password(true)
                .width(px(200.0))
                .height(px(30.0))
        });
        harness.settle();
        let point = Point { x: 12.0, y: 15.0 };
        harness.touch_down(1, point);
        if double {
            harness.touch_up(1, point);
            harness.touch_down(1, point);
        } else {
            harness.advance(LONG);
        }
        harness.touch_up(1, point);
        harness.settle();
        assert_eq!(selection(&mut harness), (0, 7 * "\u{2022}".len()));
        for node in harness.app().semantics_nodes() {
            assert!(!format!("{node:?}").contains("cret"));
        }
        harness.type_text("x");
        assert_eq!(value.get(), "x");
    }
}

#[test]
fn a_drag_held_at_the_edge_scrolls_a_long_line_to_its_end() {
    let text = "one two three four five six seven eight nine ten eleven twelve";
    for handle in [false, true] {
        let mut field = Field::long(false, text);
        let point = field.at(5);
        field.long_press(point);
        let mut finger = point;
        if handle {
            field.up(point);
            finger = grip(field.handles()[1], true);
            field.down(finger);
        }
        let edge = Point {
            x: FIELD.x1 - 2.0,
            ..finger
        };
        field.go(edge);
        field.harness.advance(TICK * 10);
        let (start, end) = field.selection();
        field.harness.advance(TICK * 10);
        let (_, later) = field.selection();
        assert!(start == 4 && later > end, "{end} then {later}");

        field.go(point);
        let (_, inside) = field.selection();
        for _ in 0..20 {
            field.harness.advance(TICK);
        }
        assert_eq!(field.selection().1, inside, "it stops away from the edge");

        field.go(edge);
        for _ in 0..400 {
            field.harness.advance(TICK);
        }
        assert_eq!(field.selection(), (4, text.len()));
        assert!(!field.harness.app().is_animating());
        field.up(edge);
    }
}

#[test]
fn a_drag_held_at_the_edge_scrolls_an_area_to_its_last_line() {
    let text = (0..30)
        .map(|line| format!("row{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    for handle in [false, true] {
        let mut field = Field::long(true, &text);
        let point = field.at(6);
        field.long_press(point);
        let mut finger = point;
        if handle {
            field.up(point);
            finger = grip(field.handles()[1], true);
            field.down(finger);
        }
        let edge = Point {
            y: FIELD.y1 + 40.0,
            ..finger
        };
        field.go(edge);
        for _ in 0..600 {
            field.harness.advance(TICK);
        }
        field.go(Point {
            x: FIELD.x1,
            ..edge
        });
        assert_eq!(field.selection(), (5, text.len()));
        field.up(edge);
        field.harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_mouse_a_key_and_an_edit_hide_the_handles() {
    let shown = || {
        let mut field = Field::new(false, "hello brave new world");
        let point = field.at(8);
        field.long_press(point);
        field.up(point);
        assert_eq!(field.handles().len(), 2);
        (field, point)
    };
    let (mut field, point) = shown();
    field.harness.click(point);
    field.harness.settle();
    assert!(field.handles().is_empty(), "a mouse");
    let (mut field, _) = shown();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    field.harness.press_key_with(Key::ArrowRight, shift);
    field.harness.settle();
    assert!(field.handles().is_empty(), "a key");
    let (mut field, _) = shown();
    field.harness.press_key(Key::Delete);
    field.harness.settle();
    assert!(field.handles().is_empty(), "an edit");
    let (mut field, _) = shown();
    field.value.set(String::from("other"));
    field.harness.settle();
    assert!(field.handles().is_empty(), "a new value");
}

#[test]
fn a_cancelled_drag_keeps_the_selection_made_so_far() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave new world");
        let point = field.at(8);
        field.long_press(point);
        let end = moved(field.at(14), 0.0, 0.0);
        field.go(end);
        assert_eq!(field.selection(), (6, 15));
        field.harness.touch_cancel(1);
        field.harness.settle();
        assert_eq!(field.selection(), (6, 15));
        assert_eq!(field.handles().len(), 2);
        let left = field.at(0);
        field.harness.move_to(left);
        field.harness.settle();
        assert_eq!(field.selection(), (6, 15), "nothing drags any more");
    }
}

#[test]
fn the_ends_mirror_in_a_field_that_reads_to_the_left() {
    let value = RwSignal::new(String::from(
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}",
    ));
    let mut harness = Harness::new(200.0, 100.0, 2.0, move || {
        text_input(value.clone())
            .width(px(200.0))
            .height(px(30.0))
            .writing_direction(WritingDirection::RightToLeft)
    });
    harness.settle();
    let point = Point { x: 190.0, y: 15.0 };
    harness.touch_down(1, point);
    harness.advance(LONG);
    harness.touch_up(1, point);
    harness.settle();
    let (start, end) = selection(&mut harness);
    assert_eq!(start, 0);
    let boxes = handles(&mut harness);
    assert_eq!(boxes.len(), 2);
    let finger = grip(boxes[0], false);
    harness.touch_down(1, finger);
    harness.touch_move(1, moved(finger, -60.0, 0.0));
    harness.settle();
    assert!(
        selection(&mut harness).1 > end,
        "the left end is the last one"
    );
    harness.touch_up(1, finger);
}

#[test]
fn a_moved_handle_damages_its_old_and_its_new_place() {
    let mut field = Field::new(false, "hello brave new world");
    let start = field.at(0);
    field.tap(start);
    field.wait();
    let finger = moved(tip(field.handles()[0]), 0.0, 14.0);
    field.down(finger);
    field.harness.touch_move(1, moved(finger, 120.0, 0.0));
    let damage = field.harness.frame().damage;
    let touches = |x: f32| {
        let (x, y) = (x as u32, (finger.y - 4.0) as u32);
        damage.iter().any(|area| {
            (area.x..area.x + area.width).contains(&x)
                && (area.y..area.y + area.height).contains(&y)
        })
    };
    let handle = tip(field.handles()[0]).x;
    assert!(touches(start.x) && touches(handle), "{damage:?}");
    assert!(!touches((start.x + handle) * 0.5), "{damage:?}");
    field.harness.assert_matches_full_repaint();
    field.up(finger);
}

#[test]
fn a_pen_selects_as_the_mouse_does() {
    let mut field = Field::new(false, "hello brave new world");
    let (from, to) = (field.at(6), field.at(9));
    let pen = Pointer::pen(PointerId(9));
    field.harness.event(InputEvent::PointerDown {
        position: from,
        button: PointerButton::Primary,
        pointer: pen,
    });
    field.harness.event(InputEvent::PointerMoved {
        position: to,
        pointer: pen,
    });
    field.harness.settle();
    assert_eq!(field.selection(), (6, 9));
    assert!(field.handles().is_empty());
}

#[test]
fn the_handles_hang_below_the_text() {
    let mut harness = Harness::new(160.0, 70.0, 2.0, || {
        let text = RwSignal::new(String::from("hello brave new"));
        let area = text_area(text).width(px(136.0)).height(px(24.0));
        panel().padding(px(12.0)).child(area)
    });
    harness.settle();
    let point = Point { x: 60.0, y: 21.0 };
    harness.touch_down(1, point);
    harness.touch_up(1, point);
    harness.settle();
    insta::assert_binary_snapshot!("caret.png", harness.png());
    harness.touch_down(1, point);
    harness.touch_up(1, point);
    harness.settle();
    insta::assert_binary_snapshot!("selection.png", harness.png());
}

#[test]
fn a_double_tap_whose_second_tap_lands_on_the_handle_selects_the_word() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave new world");
        let point = field.at(8);
        field.tap(point);
        let lower = moved(tip(field.handles()[0]), 3.0, 6.0);
        field.down(lower);
        assert_eq!(field.selection(), (6, 11));
        field.go(moved(lower, field.at(14).x - point.x, 0.0));
        assert_eq!(field.selection(), (6, 15), "a drag goes on by words");
        field.up(lower);
        assert_eq!(field.handles().len(), 2);

        field.wait();
        field.tap(point);
        field.wait();
        let lower = moved(tip(field.handles()[0]), 3.0, 6.0);
        field.tap(lower);
        let (start, end) = field.selection();
        assert_eq!(start, end, "later it only holds the handle");
    }
}

#[test]
fn taps_that_arrive_late_are_as_far_apart_as_they_were() {
    for on_handle in [false, true] {
        for (text, apart, selected) in [
            ("hello brave new world", 100, true),
            ("hello brave new world", 400, false),
            ("", 100, false),
        ] {
            let mut field = Field::new(false, text);
            let point = field.at(text.len().min(8));
            let begun = field.harness.app().now();
            field.harness.advance(Duration::from_millis(700));
            field.tap_at(point, begun);
            field.harness.advance(Duration::from_millis(700));
            let second = match field.handles().first() {
                Some(handle) if on_handle => moved(tip(*handle), 3.0, 6.0),
                _ => point,
            };
            field.tap_at(second, begun + Duration::from_millis(apart));
            let (start, end) = field.selection();
            assert_eq!(start != end, selected, "{text:?} after {apart} ms");
            if text.is_empty() {
                assert_eq!(field.touch(), TextTouch::Idle, "two taps find no word");
            }
        }
    }
}

#[test]
fn a_caret_handle_that_was_only_touched_goes_away() {
    for cancelled in [false, true] {
        let mut field = Field::new(false, "hello brave new world");
        let point = field.at(8);
        field.tap(point);
        field.wait();
        let handle = moved(tip(field.handles()[0]), 0.0, 14.0);
        field.down(handle);
        field.harness.advance(Duration::from_secs(5));
        assert_eq!(field.handles().len(), 1);
        if cancelled {
            field.harness.touch_cancel(1);
        } else {
            field.up(handle);
        }
        field.harness.advance(Duration::from_millis(4100));
        field.harness.settle();
        assert!(field.handles().is_empty());
    }
}

#[test]
fn a_long_press_beside_the_text_without_a_drag_lets_its_handle_go() {
    let mut field = Field::new(false, "hello");
    let beside = moved(field.at(5), 60.0, 0.0);
    field.long_press(beside);
    field.up(beside);
    field.harness.advance(Duration::from_millis(4100));
    field.harness.settle();
    assert!(field.handles().is_empty());
}

#[test]
fn a_press_on_the_gap_between_two_words_takes_the_nearer_one() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave new ");
        let (left, right) = (field.at(5), field.at(6));
        for (point, word) in [
            (moved(left, 0.8, 0.0), (0, 5)),
            (moved(right, -0.8, 0.0), (6, 11)),
            (moved(field.at(16), -0.8, 0.0), (12, 15)),
        ] {
            field.wait();
            field.long_press(point);
            assert_eq!(field.selection(), word);
            field.up(point);
        }
    }
    let mut field = Field::new(false, "   ");
    let point = moved(field.at(1), 1.0, 0.0);
    field.long_press(point);
    let (start, end) = field.selection();
    assert!(start < end, "blank text is still selected");
}

#[test]
fn a_finger_that_rests_near_an_edge_scrolls_nothing() {
    let text = (0..30)
        .map(|line| format!("row{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut field = Field::new(true, &text);
    let top = Point {
        x: 50.0,
        y: FIELD.y0 + 6.0,
    };
    for handle in [false, true] {
        field.wait();
        field.long_press(top);
        let mut finger = top;
        if handle {
            field.up(top);
            finger = grip(field.handles()[1], true);
            field.down(finger);
        }
        field.go(moved(finger, 2.0, -1.0));
        let (before, places) = (field.selection(), field.handles());
        for _ in 0..40 {
            field.harness.advance(TICK);
        }
        assert_eq!(field.selection(), before);
        assert_eq!(field.handles(), places, "the text stays where it is");
        if !handle {
            field.go(moved(finger, 0.0, -30.0));
            for _ in 0..40 {
                field.harness.advance(TICK);
            }
            assert!(field.selection().0 < before.0, "a move to the edge scrolls");
        }
        field.up(finger);
    }
}

/// Drags the handle at `at` of a selection to every place on its line and
/// checks that a finger that trembles there changes nothing.
fn trembles(direction: WritingDirection, text: &'static str, word: usize) {
    for last in [false, true] {
        let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
            text_area(RwSignal::new(String::from(text)))
                .width(px(WINDOW.0))
                .height(px(60.0))
                .writing_direction(direction)
        });
        harness.settle();
        let press = Point {
            x: word as f32,
            y: 9.0,
        };
        harness.touch_down(1, press);
        harness.advance(LONG);
        harness.touch_up(1, press);
        harness.settle();
        let chosen = selection(&mut harness);
        assert!(chosen.0 < chosen.1);
        for right in [false, true] {
            let handle = handles(&mut harness)[usize::from(right)];
            let finger = grip(handle, right);
            harness.touch_down(1, finger);
            harness.touch_move(1, moved(finger, 0.4, 0.0));
            harness.settle();
            for step in 0..150 {
                let to = Point {
                    x: if last {
                        150.0 - step as f32
                    } else {
                        step as f32
                    } * 2.0,
                    ..finger
                };
                harness.touch_move(1, to);
                harness.settle();
                harness.touch_move(1, moved(to, 0.2, 0.0));
                harness.settle();
                let first = selection(&mut harness);
                for tremble in [0.0, 0.2, 0.0, 0.2] {
                    harness.touch_move(1, moved(to, tremble, 0.0));
                    harness.settle();
                    let now = selection(&mut harness);
                    let off = now.0.abs_diff(first.0) + now.1.abs_diff(first.1);
                    assert!(off <= 4, "{text} at {to:?}: {first:?} then {now:?}");
                }
            }
            harness.touch_cancel(1);
            harness.settle();
        }
    }
}

#[test]
fn a_trembling_finger_keeps_the_end_in_text_of_mixed_direction() {
    let hebrew = "abc \u{5d9}\u{5dc}\u{5d3}\u{5d9}\u{5dd} \u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} def";
    for word in [10, 40, 70, 100, 120] {
        trembles(WritingDirection::LeftToRight, hebrew, word);
    }
    let latin =
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} hello \u{5e2}\u{5d5}\u{5dc}\u{5dd} \u{5d9}\u{5dc}\u{5d3}";
    for word in [290, 250, 210, 180] {
        trembles(WritingDirection::RightToLeft, latin, word);
    }
}

#[test]
fn a_finger_that_trembles_where_the_direction_turns_changes_nothing() {
    let text = "abc \u{5d9}\u{5dc}\u{5d3} \u{5e9}\u{5dc}\u{5d5}\u{5dd} def";
    let mut field = Field::new(false, text);
    let point = field.at(1);
    field.long_press(point);
    field.up(point);
    assert_eq!(field.selection(), (0, 3));
    let finger = grip(field.handles()[1], true);
    field.down(finger);
    let text_end = text.len();
    let far = (field.at(text_end).x - field.at(3).x + 4.0) * 2.0;
    let steps = far as i32;
    for step in (0..steps).chain((0..steps).rev()) {
        let to = moved(finger, step as f32 * 0.5, 0.0);
        field.go(to);
        field.go(moved(to, -0.4, 0.0));
        let (_, end) = field.selection();
        for tremble in [0.0, -0.4, 0.0] {
            field.go(moved(to, tremble, 0.0));
            let (_, now) = field.selection();
            assert!(now.abs_diff(end) <= 2, "{step}: {end} then {now}");
        }
        if step + 1 == steps {
            assert_eq!(field.selection(), (0, text_end));
        }
    }
    field.up(finger);
}

#[test]
fn an_end_past_its_run_stays_at_the_edge_of_the_run() {
    let text =
        "abc \u{5d9}\u{5dc}\u{5d3} \u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} def";
    let mut field = Field::new(false, text);
    let point = moved(field.at(13), 1.0, 0.0);
    field.long_press(point);
    field.up(point);
    assert_eq!(field.selection(), (11, 19));
    let end = field.handles()[0];
    let finger = grip(end, false);
    field.down(finger);
    let past = moved(finger, field.at(2).x - tip(end).x, 0.0);
    field.go(past);
    assert_eq!(field.selection(), (11, 28));
    field.go(moved(past, 0.2, 0.0));
    assert_eq!(field.selection(), (11, 28));
    field.up(past);
}

#[test]
fn an_end_that_comes_from_the_other_side_takes_its_run_at_once() {
    let text =
        "abc \u{5d9}\u{5dc}\u{5d3} \u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} def";
    let mut field = Field::new(false, text);
    let point = moved(field.at(13), 1.0, 0.0);
    field.long_press(point);
    field.up(point);
    let end = field.handles()[0];
    let finger = grip(end, false);
    field.down(finger);
    let to = |field: &Field, byte: usize| moved(finger, field.at(byte).x - tip(end).x, 0.0);
    field.go(to(&field, 31));
    assert!(field.selection().1 > 28, "{:?}", field.selection());
    field.go(to(&field, 1));
    assert_eq!(field.selection(), (11, 28));
}

#[test]
fn an_end_that_was_dragged_past_the_text_comes_back_with_the_finger() {
    for area in [false, true] {
        for at_once in [false, true] {
            let mut field = Field::new(area, "hello brave new world");
            let point = field.at(13);
            field.long_press(point);
            field.up(point);
            let finger = grip(field.handles()[1], true);
            field.down(finger);
            let base = field.at(15).x;
            if !at_once {
                field.go(moved(finger, field.at(19).x - base, 0.0));
            }
            field.go(moved(finger, field.at(21).x - base + 25.0, 0.0));
            assert_eq!(field.selection(), (12, 21), "the whole word");
            let back = moved(finger, field.at(18).x - base, 0.0);
            field.go(back);
            assert_eq!(field.selection(), (12, 18));
            field.up(back);
        }
    }
}

#[test]
fn a_touch_that_is_taken_away_opens_no_menu() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave new world");
        let point = field.at(8);
        field.long_press(point);
        field.harness.touch_cancel(1);
        field.harness.settle();
        assert_eq!(field.touch(), TextTouch::Idle);
        assert_eq!((field.selection(), field.handles().len()), ((6, 11), 2));

        let finger = grip(field.handles()[1], true);
        field.down(finger);
        field.up(finger);
        assert_eq!(field.touch(), TextTouch::Menu, "a lift opens it");
        field.down(finger);
        field.go(moved(finger, 40.0, 0.0));
        field.harness.touch_cancel(1);
        field.harness.settle();
        assert_eq!(field.touch(), TextTouch::Idle);
        assert_eq!(field.handles().len(), 2);
    }
}

#[test]
fn an_end_inside_a_word_grows_by_characters() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave new world");
        let point = field.at(8);
        field.long_press(point);
        field.up(point);
        let width = |field: &Field, to: usize| field.at(to).x - field.at(11).x;
        let finger = grip(field.handles()[1], true);
        field.down(finger);
        let back = moved(finger, width(&field, 9), 0.0);
        field.go(back);
        field.up(back);
        assert_eq!(field.selection(), (6, 9));
        let base = field.at(9).x;
        let finger = grip(field.handles()[1], true);
        field.down(finger);
        let to = moved(finger, field.at(10).x - base, 0.0);
        field.go(to);
        assert_eq!(field.selection(), (6, 10), "one character");
        let to = moved(finger, field.at(14).x - base, 0.0);
        field.go(to);
        assert_eq!(field.selection(), (6, 15), "past the word it takes words");
        field.up(to);
    }
}

#[test]
fn a_drag_after_a_long_press_lifts_the_text_at_the_first_new_line() {
    let text = "row1 one\nrow2 two\nrow3 one\nrow4 two";
    let mut field = Field::new(true, text);
    let point = moved(field.at(2), 0.0, 0.0);
    field.long_press(point);
    let line = field.at(12).y - field.at(2).y;
    field.go(moved(point, 0.0, line));
    assert_eq!(field.selection(), (0, 4), "the text goes up instead");
    field.go(moved(point, 0.0, line * 2.4));
    assert_eq!(field.selection(), (0, 13), "and stays above the finger");
    field.up(point);
}

#[test]
fn handles_come_back_with_the_focus_of_the_window() {
    let mut field = Field::new(false, "hello brave new world");
    let point = field.at(8);
    field.long_press(point);
    field.up(point);
    let shown = field.handles();
    let finger = grip(shown[1], true);
    field.down(finger);
    field.harness.event(InputEvent::WindowFocus(false));
    field.harness.settle();
    assert!(field.handles().is_empty());
    field.harness.event(InputEvent::WindowFocus(true));
    field.harness.settle();
    assert_eq!(field.handles(), shown);
    field.go(moved(finger, 60.0, 0.0));
    assert_eq!(field.selection(), (6, 11), "the drag is over");

    field.harness.event(InputEvent::WindowFocus(false));
    field.value.set(String::from("other"));
    field.harness.settle();
    field.harness.event(InputEvent::WindowFocus(true));
    field.harness.settle();
    assert!(field.handles().is_empty(), "another selection has none");
}

#[test]
fn a_number_in_a_field_for_any_text_is_selected_as_words() {
    for area in [false, true] {
        let mut field = Field::new(area, "-5.25");
        let point = moved(field.at(2), 1.0, 0.0);
        field.long_press(point);
        assert_eq!(field.selection(), (1, 5));
        field.up(point);
    }
}

#[test]
fn a_mouse_and_a_pen_reach_the_text_under_a_handle() {
    for pen in [false, true] {
        let mut field = Field::new(true, "hello brave\nnew world");
        let point = field.at(8);
        field.long_press(point);
        field.up(point);
        let on = moved(tip(field.handles()[1]), 6.0, 9.0);
        let end = moved(on, -30.0, 0.0);
        let (pointer, button) = (Pointer::pen(PointerId(9)), PointerButton::Primary);
        if pen {
            field.harness.event(InputEvent::PointerDown {
                position: on,
                button,
                pointer,
            });
        } else {
            field.harness.button_down(on);
        }
        field.harness.settle();
        let (caret, rest) = field.selection();
        assert_eq!(caret, rest, "the press places the caret");
        assert!(caret > 12, "in the line under the handle");
        assert!(field.handles().is_empty());
        if pen {
            field.harness.event(InputEvent::PointerMoved {
                position: end,
                pointer,
            });
        } else {
            field.harness.move_to(end);
        }
        field.harness.settle();
        assert_eq!(field.selection().1, caret, "and the drag selects from it");
        assert!(field.selection().0 < caret);
    }
}

#[test]
fn a_text_that_the_app_replaces_ends_the_handle_and_its_drag() {
    for area in [false, true] {
        let mut field = Field::new(area, "cat");
        let end = moved(field.at(3), 1.0, 0.0);
        field.tap(end);
        field.wait();
        assert_eq!(field.selection(), (3, 3));
        let finger = grip(field.handles()[0], true);
        field.down(finger);
        field.go(moved(finger, 1.0, 0.0));
        field.value.set(String::from("dog"));
        field.harness.settle();
        assert_eq!(field.selection(), (3, 3), "the caret is where it was");
        assert!(field.handles().is_empty());
        field.go(moved(finger, -60.0, 0.0));
        assert_eq!(field.selection(), (3, 3), "the drag is over");
        field.up(finger);
        assert!(field.handles().is_empty());
    }
}

/// Drags a handle, the selection of a long press or the caret to a place
/// between two characters or two words, waits there for `rest`, and lifts the finger
/// `roll` further on. Returns what was selected before and after that.
fn lifted(kind: usize, rest: u64, roll: f32) -> [(usize, usize); 2] {
    let mut field = Field::new(true, "hello brave new world");
    let point = moved(field.at(8), 1.0, 0.0);
    let (from, to) = match kind {
        0 => {
            field.long_press(point);
            field.up(point);
            let handle = field.handles()[1];
            let to = field.at(9).x - tip(handle).x;
            (grip(handle, true), to)
        }
        1 => (point, field.at(16).x - 2.0 - point.x),
        _ => {
            field.tap(point);
            field.wait();
            let handle = field.handles()[0];
            let to = field.at(15).x - tip(handle).x;
            (grip(handle, true), to)
        }
    };
    if kind == 1 {
        field.long_press(from);
    } else {
        field.down(from);
    }
    let at = moved(from, to, 0.0);
    field.go(moved(from, to * 0.5, 0.0));
    field.go(at);
    field.harness.advance(Duration::from_millis(rest));
    field.harness.settle();
    let before = field.selection();
    field.harness.advance(Duration::from_millis(4));
    field.go(moved(at, roll * 0.5, 0.0));
    field.harness.advance(Duration::from_millis(4));
    field.up(moved(at, roll, 0.0));
    [before, field.selection()]
}

#[test]
fn a_finger_that_rolls_as_it_lifts_changes_nothing() {
    for kind in 0..3 {
        for roll in [-7.0, 7.0] {
            let [before, after] = lifted(kind, 400, roll);
            assert_eq!(after, before, "{kind} rolls by {roll}");
        }
    }
}

#[test]
fn a_finger_that_moves_on_until_it_lifts_selects_up_to_there() {
    for (kind, way) in [(0, -7.0), (1, -60.0), (2, 7.0)] {
        let [before, after] = lifted(kind, 20, way);
        assert_ne!(after, before, "{kind} did not rest");
        let [before, after] = lifted(kind, 400, way * 9.0);
        assert_ne!(after, before, "{kind} went far");
    }
}

#[test]
fn the_middle_of_a_word_is_where_it_looks_so() {
    let text = "a \u{754c}\u{754c}iiiiiiii b WWWWiiiiiiiiii";
    let mut field = Field::new(false, text);
    let point = moved(field.at(0), 1.0, 0.0);
    field.long_press(point);
    field.up(point);
    let end = field.handles()[1];
    let word = text.find('W').expect("the word");
    let (start, stop) = (field.at(word).x, field.at(text.len()).x);
    let finger = grip(end, true);
    field.down(finger);
    let to = |x: f32| moved(finger, x - tip(end).x, 0.0);
    let middle = (start + stop) * 0.5;
    field.go(to(middle - 3.0));
    assert_eq!(field.selection(), (0, word), "before the middle");
    field.go(to(middle + 3.0));
    assert_eq!(field.selection(), (0, text.len()), "past the middle");
    field.up(finger);
}

#[test]
fn a_handle_under_the_last_line_of_the_window_can_be_dragged() {
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, || {
        let text = RwSignal::new(String::from("one two six ten one\nhello brave new world"));
        panel()
            .column()
            .width(px(WINDOW.0))
            .height(px(WINDOW.1))
            .child(panel().grow(1.0))
            .child(text_area(text).height(px(40.0)).shrink(0.0))
    });
    harness.settle();
    let point = Point {
        x: 50.0,
        y: WINDOW.1 - 9.0,
    };
    harness.touch_down(1, point);
    harness.advance(LONG);
    harness.touch_up(1, point);
    harness.settle();
    assert_eq!(selection(&mut harness), (26, 31));
    let end = handles(&mut harness)[1];
    assert!(
        end.y0 <= WINDOW.1 - 24.0,
        "a part of it is in reach: {end:?}"
    );
    let finger = Point {
        x: end.x0 + 34.0,
        y: WINDOW.1 - 4.0,
    };
    harness.touch_down(1, finger);
    harness.touch_move(1, moved(finger, 0.5, 0.0));
    harness.settle();
    assert_eq!(
        selection(&mut harness),
        (26, 31),
        "it stays under the finger"
    );
    harness.touch_move(1, moved(finger, 100.0, 0.0));
    harness.settle();
    assert_eq!(selection(&mut harness), (26, 41));
}

#[test]
fn a_field_for_one_value_is_selected_whole() {
    let part = "X one@example.org";
    type Setup = fn(Element<TextInput>) -> Element<TextInput>;
    let setups: [(Setup, &str); 8] = [
        (|field| field.purpose(ImePurpose::Number), "X"),
        (|field| field.purpose(ImePurpose::Email), "X"),
        (|field| field.purpose(ImePurpose::Phone), "X"),
        (|field| field.purpose(ImePurpose::Url), "X"),
        (|field| field.purpose(ImePurpose::Normal), part),
        (
            |field| field.purpose(ImePurpose::Email).purpose(ImePurpose::Normal),
            part,
        ),
        (
            |field| select_all_by_touch(field).purpose(ImePurpose::Normal),
            "X",
        ),
        (
            |field| select_all_by_touch(field.purpose(ImePurpose::Normal)),
            "X",
        ),
    ];
    for (place, (setup, left)) in setups.into_iter().enumerate() {
        let value = RwSignal::new(String::from("ada one@example.org"));
        let bound = value.clone();
        let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
            setup(text_input(bound.clone()))
        });
        harness.settle();
        let point = Point { x: 5.0, y: 8.0 };
        harness.touch_down(1, point);
        harness.advance(LONG);
        harness.touch_up(1, point);
        harness.type_text("X");
        assert_eq!(value.get(), left, "setup {place}");
    }
}

#[test]
fn a_drag_at_the_edge_scrolls_once_for_each_frame_at_one_speed() {
    let text =
        "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen";
    let ends = [4, 8, 16].map(|step| {
        let mut field = Field::long(false, text);
        let point = field.at(5);
        field.long_press(point);
        field.go(Point {
            x: FIELD.x1 - 12.0,
            ..point
        });
        let mut starts = Vec::new();
        for _ in 0..(480 / step) {
            field.harness.advance(Duration::from_millis(step));
            starts.push(field.handles().first().map_or(-1.0, |handle| handle.x0));
        }
        let moves = starts.windows(2).filter(|pair| pair[0] != pair[1]).count();
        (field.selection().1, moves)
    });
    assert!(ends[0].0 == ends[1].0 && ends[1].0 == ends[2].0, "{ends:?}");
    assert!(
        ends[0].1 > ends[2].1 * 3,
        "each frame moves the text: {ends:?}"
    );
}

#[test]
fn the_handles_of_a_field_inside_an_overlay_can_be_dragged() {
    for layer in [Layer::Floating, Layer::Popup, Layer::Tooltip, Layer::Dialog] {
        let open = RwSignal::new(true);
        let shown = open.clone();
        let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
            panel().overlay_in(
                layer,
                shown.clone(),
                Placement::Window(Point { x: 20.0, y: 20.0 }),
                || {
                    let text = RwSignal::new(String::from("hello brave new world"));
                    panel()
                        .width(px(240.0))
                        .height(px(120.0))
                        .child(text_input(text).width(px(200.0)).height(px(30.0)))
                },
            )
        });
        harness.settle();
        let point = Point { x: 80.0, y: 35.0 };
        harness.touch_down(1, point);
        harness.advance(LONG);
        harness.touch_up(1, point);
        harness.settle();
        assert_eq!(selection(&mut harness), (6, 11), "{layer:?}");
        let finger = grip(handles(&mut harness)[1], true);
        harness.touch_down(1, finger);
        harness.touch_move(1, moved(finger, 90.0, 0.0));
        harness.settle();
        assert_eq!(selection(&mut harness), (6, 21), "{layer:?}");
        harness.touch_up(1, finger);
        harness.settle();
        assert!(open.get(), "{layer:?} stays open");
    }
}

#[test]
fn an_area_that_ends_at_the_window_scrolls_for_a_finger_at_its_bottom() {
    let text = (0..60)
        .map(|line| format!("row{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    for handle in [false, true] {
        let text = text.clone();
        let length = text.len();
        let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
            text_area(RwSignal::new(text.clone()))
                .width(px(WINDOW.0))
                .height(px(WINDOW.1))
        });
        harness.settle();
        harness.move_to(Point { x: 10.0, y: 50.0 });
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: -9999.0 },
        });
        harness.settle();
        let mut finger = Point { x: 10.0, y: 60.0 };
        harness.touch_down(1, finger);
        harness.advance(LONG);
        harness.settle();
        if handle {
            harness.touch_up(1, finger);
            harness.settle();
            finger = grip(handles(&mut harness)[1], true);
            harness.touch_down(1, finger);
        }
        harness.touch_move(
            1,
            Point {
                y: WINDOW.1 - 2.0,
                ..finger
            },
        );
        for _ in 0..600 {
            harness.advance(TICK);
        }
        let (_, end) = selection(&mut harness);
        assert!(end + 24 > length, "handle {handle}: {end} of {length}");
        harness.touch_up(1, finger);
    }
}

#[test]
fn the_menu_opens_when_the_finger_that_selected_lifts() {
    for area in [false, true] {
        for double in [false, true] {
            let mut field = Field::new(area, "hello brave new world");
            let point = field.at(8);
            if double {
                field.tap(point);
                assert_eq!(field.touch(), TextTouch::Idle, "a tap opens nothing");
                field.down(point);
            } else {
                field.long_press(point);
            }
            assert_eq!(field.touch(), TextTouch::Drags);
            let end = field.at(14);
            field.go(end);
            assert_eq!(field.touch(), TextTouch::Drags);
            field.up(end);
            assert_eq!(field.touch(), TextTouch::Menu);

            field.harness.app().close_text_menu();
            assert_eq!(field.touch(), TextTouch::Idle);
            assert_eq!(field.handles().len(), 2, "the selection stays");
            let finger = grip(field.handles()[1], true);
            field.down(finger);
            field.go(moved(finger, 30.0, 0.0));
            assert_eq!(field.touch(), TextTouch::Drags);
            field.harness.touch_cancel(1);
            field.harness.settle();
            assert_eq!(field.touch(), TextTouch::Idle, "nobody lifted it");

            field.wait();
            field.tap(point);
            assert_eq!(field.touch(), TextTouch::Idle, "a tap ends the selection");
        }
    }
}

#[test]
fn a_long_press_without_text_under_it_opens_the_menu() {
    for area in [false, true] {
        for text in ["", "hi"] {
            let mut field = Field::new(area, text);
            let point = moved(field.at(text.len()), 60.0, 0.0);
            field.tap(point);
            field.tap(point);
            assert_eq!(field.touch(), TextTouch::Idle, "two taps are for a word");
            field.wait();
            field.long_press(point);
            assert_eq!(field.touch(), TextTouch::Drags);
            field.up(point);
            assert_eq!(field.touch(), TextTouch::Menu);
            field.harness.advance(Duration::from_secs(5));
            field.harness.settle();
            assert!(field.handles().is_empty());
            assert_eq!(field.touch(), TextTouch::Menu, "it outlives the handle");
            field.keyboard(|edit| {
                let end = edit.selection.1;
                edit.replace = vec![(end..end, String::from("x"))];
                edit.selection = (end + 1, end + 1);
            });
            assert_eq!(field.touch(), TextTouch::Idle);
        }
    }
}

#[test]
fn a_tap_on_the_handle_of_the_caret_opens_the_menu_and_the_next_one_closes_it() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave new world");
        let point = field.at(8);
        field.tap(point);
        field.wait();
        for wanted in [TextTouch::Menu, TextTouch::Idle, TextTouch::Menu] {
            let finger = grip(field.handles()[0], true);
            field.tap(finger);
            assert_eq!(field.touch(), wanted);
        }

        let finger = grip(field.handles()[0], true);
        field.down(finger);
        field.go(moved(finger, 40.0, 0.0));
        assert_eq!(field.touch(), TextTouch::Drags);
        field.up(moved(finger, 40.0, 0.0));
        assert_eq!(field.touch(), TextTouch::Menu, "it comes back after a drag");

        field.harness.app().close_text_menu();
        let finger = grip(field.handles()[0], true);
        field.down(finger);
        field.go(moved(finger, -40.0, 0.0));
        field.go(finger);
        field.up(finger);
        assert_eq!(field.touch(), TextTouch::Idle, "a drag is no tap");

        let finger = grip(field.handles()[0], true);
        field.down(finger);
        field.harness.touch_cancel(1);
        field.harness.settle();
        assert_eq!(field.touch(), TextTouch::Idle, "nor is a lost finger");
    }
}

#[test]
fn a_tap_soon_after_a_copy_opens_the_menu() {
    let mut field = Field::new(false, "hello brave new world");
    field
        .harness
        .app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    let point = field.at(8);
    let copy = |field: &mut Field| {
        field.wait();
        field.long_press(point);
        field.up(point);
        field
            .harness
            .event(InputEvent::Clipboard(ClipboardAction::Copy));
    };
    copy(&mut field);
    for _ in 0..2 {
        field.wait();
        field.tap(point);
        assert_eq!(field.touch(), TextTouch::Menu);
    }
    field.harness.advance(Duration::from_secs(16));
    field.tap(point);
    assert_eq!(field.touch(), TextTouch::Idle, "long after it");

    for edit in [ClipboardAction::Cut, ClipboardAction::Paste] {
        copy(&mut field);
        field.harness.event(InputEvent::Clipboard(edit));
        field.harness.settle();
        assert_eq!(field.touch(), TextTouch::Idle, "{edit:?} closes it");
        field.wait();
        field.tap(point);
        assert_eq!(field.touch(), TextTouch::Idle, "{edit:?} was an edit");
    }

    copy(&mut field);
    field.value.set(String::from("hello from the app"));
    field.harness.settle();
    field.wait();
    field.tap(point);
    assert_eq!(field.touch(), TextTouch::Menu, "the app wrote the text");
}

#[test]
fn the_menu_ends_with_its_selection_and_waits_for_the_window() {
    let open = || {
        let mut field = Field::new(false, "hello brave new world");
        let point = field.at(8);
        field.long_press(point);
        field.up(point);
        assert_eq!(field.touch(), TextTouch::Menu);
        field
    };
    let mut field = open();
    field.harness.press_key(Key::ArrowRight);
    assert_eq!(field.touch(), TextTouch::Idle);

    let mut field = open();
    field.value.set(String::from("other"));
    field.harness.app().apply_updates();
    assert_eq!(field.touch(), TextTouch::Idle);

    let mut field = open();
    field.harness.press_key(Key::Tab);
    field.harness.app().clear_focus();
    assert_eq!(field.touch(), TextTouch::Idle);

    let mut field = open();
    field.harness.event(InputEvent::WindowFocus(false));
    field.harness.settle();
    assert_eq!(field.touch(), TextTouch::Idle);
    field.harness.event(InputEvent::WindowFocus(true));
    field.harness.settle();
    assert_eq!(field.touch(), TextTouch::Menu);

    let mut field = Field::new(false, "");
    let point = field.at(0);
    field.long_press(point);
    field.up(point);
    assert_eq!(field.touch(), TextTouch::Menu);
    for focused in [false, true] {
        field.harness.event(InputEvent::WindowFocus(focused));
        field.harness.settle();
        assert_eq!(field.touch(), TextTouch::Idle, "the menu of a caret");
    }
}

#[test]
fn the_menu_of_a_caret_ends_when_the_app_moves_the_caret() {
    let caret = RwSignal::new(CaretRange::default());
    let bound = caret.clone();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        text_area(RwSignal::new(String::from("hello brave")))
            .selection(bound.clone())
            .width(px(WINDOW.0))
            .height(px(WINDOW.1))
    });
    harness.settle();
    let beside = Point { x: 200.0, y: 60.0 };
    harness.touch_down(1, beside);
    harness.advance(LONG);
    harness.touch_up(1, beside);
    harness.settle();
    harness.advance(Duration::from_secs(5));
    harness.settle();
    assert!(handles(&mut harness).is_empty());
    assert_eq!(harness.app().text_touch(), TextTouch::Menu);
    let before = caret.get();
    for moved in [CaretRange::default(), before] {
        caret.set(moved);
        harness.settle();
        assert_eq!(harness.app().text_touch(), TextTouch::Idle);
    }
}

#[test]
fn the_keyboard_takes_an_open_menu_to_what_it_selects() {
    for area in [false, true] {
        let mut field = Field::new(area, "hello brave");
        let point = field.at(8);
        field.tap(point);
        field.keyboard(|edit| edit.composing = Some(6..11));
        assert_eq!(field.handles().len(), 1, "a mark leaves the handle");

        field.keyboard(|edit| edit.selection = (0, 5));
        assert_eq!(field.touch(), TextTouch::Idle);
        assert!(field.handles().is_empty());

        field.wait();
        field.long_press(point);
        field.up(point);
        field.keyboard(|edit| edit.selection = (0, 11));
        assert_eq!(field.touch(), TextTouch::Menu);
        assert_eq!(field.handles().len(), 2);
        field.harness.advance(Duration::from_secs(5));
        field.harness.settle();
        assert_eq!(field.handles().len(), 2, "they stay");
        field.keyboard(|edit| edit.selection = (11, 11));
        assert_eq!(field.touch(), TextTouch::Idle);
    }
}

#[test]
fn a_lift_after_a_scroll_at_the_edge_keeps_what_it_selected() {
    let text = (0..60)
        .map(|line| format!("row{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    for ticks in 10..60 {
        let mut field = Field::long(true, &text);
        let point = field.at(6);
        field.long_press(point);
        let edge = Point {
            y: FIELD.y1 + 14.0,
            ..point
        };
        field.go(edge);
        for _ in 0..ticks {
            field.harness.advance(TICK);
        }
        field.harness.settle();
        let selected = field.selection();
        field.up(edge);
        assert_eq!(field.selection(), selected, "after {ticks} frames");
    }
}
