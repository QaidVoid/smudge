use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use smudge_core::element::{AnyElement, Element, IntoElement, show};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Handled, ImePurpose, InputEvent, Key};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_platform::WindowOptions;
use smudge_platform::backend::ExternalEvent;
use smudge_test::TestEditor;
use smudge_text::{TextAreaExt, TextInput, TextInputExt, TextSystem, text_area, text_input};

use super::{Call, characters};
use crate::host::{Host, services};
use crate::motion::Motion;
use crate::{run, wire};
use android_field::Field;

mod android_field;
mod menu_tests;

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

const SCALE: f32 = 2.0;
/// The height of a field in the view, in physical pixels.
const ROW: f32 = 60.0;
/// Android's code for the key that deletes backwards.
const DELETE_KEY: i32 = 67;
/// What the clock of Java says when a phone starts. It is far past every time
/// that the tests give, so the time between two taps is the one they say, however
/// slow the machine is.
const LATER: i64 = 3_600_000_000_000;
/// How many frames an app may draw before it rests.
const MOST_FRAMES: u32 = 500;

fn log(text: &str) {
    LOG.with_borrow_mut(|log| log.push(String::from(text)));
}

/// A phone whose app shows fields below each other, as Java sees it.
struct Phone {
    host: Host,
    time: i64,
}

/// What the keyboard reads of a text.
#[derive(Debug, PartialEq)]
struct Text {
    start: i32,
    state: [i32; 4],
    text: String,
}

/// What the keyboard reads of the places, in pixels of the view.
struct Places {
    selection: (i32, i32),
    /// Android's bits for what shows, and the rectangle.
    caret: (i32, Rect),
    mark: Vec<(char, i32, Rect)>,
}

/// What happens to the clipboard.
#[derive(Debug, PartialEq)]
enum Clip {
    Read,
    Took(String),
}

type Rows = Vec<AnyElement>;

impl Phone {
    fn new(build: impl Fn() -> Rows + 'static) -> Phone {
        let build = Rc::new(build);
        let main = move || {
            let build = Rc::clone(&build);
            let view = move || {
                TextSystem::bundled_only().install();
                let mut column = panel().column().width(px(200.0));
                for row in build() {
                    column = column.child(row);
                }
                column
            };
            run::run(WindowOptions::default(), view).expect("the options are sound");
        };
        let mut host = Host::new(main, log).expect("a pair of sockets");
        host.wakes(LATER).expect("a descriptor");
        host.create(1, 0, 0, SCALE);
        host.started(1);
        host.resized(1, 400, 800, SCALE);
        host.focus(1, true);
        let mut phone = Phone { host, time: 0 };
        phone.refresh();
        phone
    }

    /// A phone with the caret at the end of `text` in one field.
    fn typing(text: &str, area: bool) -> (Phone, RwSignal<String>, i32) {
        Phone::limited(text, area, None)
    }

    /// Like [`Phone::typing`], with a field that takes no more than `most`
    /// characters.
    fn limited(text: &str, area: bool, most: Option<usize>) -> (Phone, RwSignal<String>, i32) {
        let value = RwSignal::new(String::from(text));
        let bound = value.clone();
        let mut phone = Phone::new(move || {
            vec![if area {
                let area = text_area(bound.clone()).height(px(ROW * 4.0 / SCALE));
                match most {
                    Some(most) => area.max_length(most).into_any(),
                    None => area.into_any(),
                }
            } else {
                text_input(bound.clone()).height(px(ROW / SCALE)).into_any()
            }]
        });
        phone.tap(390.0, ROW / 2.0);
        let connection = phone.connect();
        let end = text.encode_utf16().count() as i32;
        phone.call(connection, wire::SELECT, end, end);
        (phone, value, connection)
    }

    fn header(&self, place: usize) -> i32 {
        self.host.canvas.encoder.borrow().ints()[place].get()
    }

    fn asks(&self, request: i32) -> bool {
        self.header(wire::REQUESTS) & request != 0
    }

    /// The selection and the mark that Android was told last.
    fn told(&self) -> [i32; 4] {
        [
            self.header(wire::SELECTION_START),
            self.header(wire::SELECTION_END),
            self.header(wire::MARK_START),
            self.header(wire::MARK_END),
        ]
    }

    /// Lets the app work until it rests, and returns all that it asked for.
    fn refresh(&mut self) -> i32 {
        self.host.woke();
        let mut asked = self.header(wire::REQUESTS);
        let mut frames = 0;
        while self.asks(wire::FRAME) {
            assert!(frames < MOST_FRAMES, "each frame asks for another one");
            frames += 1;
            self.time += 16_000_000;
            self.host.frame(1, self.time);
            asked |= self.header(wire::REQUESTS);
        }
        asked
    }

    fn finger(&mut self, action: i32, x: f32, y: f32) {
        self.time += 1_000_000;
        self.host.motion(
            1,
            Motion {
                action,
                which: 0,
                buttons: 0,
                who: &[0, 1],
                times: &[self.time],
                axes: &[x, y, 1.0, 0.0, 0.0],
            },
        );
    }

    /// Taps once and returns all that the app asked for.
    fn tap(&mut self, x: f32, y: f32) -> i32 {
        self.finger(wire::DOWN, x, y);
        let asked = self.header(wire::REQUESTS);
        self.finger(wire::UP, x, y);
        asked | self.header(wire::REQUESTS)
    }

    fn connect(&mut self) -> i32 {
        self.host.connect(1);
        self.header(wire::CONNECTION)
    }

    fn call(&mut self, connection: i32, what: i32, a: i32, b: i32) -> bool {
        self.host.edit(Call {
            connection,
            what,
            a,
            b,
            caret: 0,
            text: String::new(),
        });
        self.header(wire::ANSWER) != 0
    }

    /// Sends a key down through a connection, and returns whether the app took it.
    fn send_key(&mut self, connection: i32, code: i32, state: i32) -> bool {
        self.host.key(1, connection, 0, code, state, 0);
        self.header(wire::ANSWER) != 0
    }

    /// Copies, cuts or pastes as the keyboard's own panel does, and returns
    /// whether the app let it, with what happened to the clipboard.
    fn clip(&mut self, connection: i32, action: i32, held: &str) -> (bool, Vec<Clip>) {
        self.host.clipboard(1, connection, action, None);
        let let_it = self.header(wire::ANSWER) != 0;
        (let_it, self.follow(held))
    }

    /// Does what the app asks of the clipboard, which holds `held` at first, and
    /// passes over what a long press lets a finger feel.
    fn follow(&mut self, held: &str) -> Vec<Clip> {
        let mut clips = Vec::new();
        loop {
            let service = self.host.service();
            let text = self.host.canvas.services.text.borrow().clone();
            match service {
                0 => return clips,
                services::READ => {
                    clips.push(Clip::Read);
                    let held = Some(String::from(held));
                    self.host.clipboard(1, 0, services::HAS_TEXT, held);
                }
                services::COPY | services::COPY_SECRET | services::CUT | services::CUT_SECRET => {
                    clips.push(Clip::Took(text));
                    self.host.clipboard(1, 0, services::HAS_COPY, None);
                }
                services::LONG_PRESS => {}
                _ => panic!("the app asked for service {service}"),
            }
        }
    }

    fn write(&mut self, connection: i32, what: i32, text: &str, caret: i32) -> bool {
        self.replace(connection, what, (0, 0), text, caret)
    }

    fn replace(
        &mut self,
        connection: i32,
        what: i32,
        (a, b): (i32, i32),
        text: &str,
        caret: i32,
    ) -> bool {
        self.host.edit(Call {
            connection,
            what,
            a,
            b,
            caret,
            text: String::from(text),
        });
        self.header(wire::ANSWER) != 0
    }

    /// Presses a key and lets it go, and returns whether the app took it.
    fn key(&mut self, code: i32, state: i32, character: Option<char>) -> bool {
        let character = character.map_or(0, |character| character as i32);
        self.host.key(1, 0, 0, code, state, character);
        let took = self.header(wire::ANSWER) != 0;
        self.host.key(1, 0, wire::KEY_UP, code, state, character);
        took
    }

    /// Turns a wheel over the first field until its start shows.
    fn scroll_up(&mut self) {
        let position = Point { x: 50.0, y: 50.0 };
        let delta = Point {
            x: 0.0,
            y: -10_000.0,
        };
        let app = self.host.app.as_mut().expect("the app");
        app.event(ExternalEvent::Input(vec![
            InputEvent::pointer_moved(position),
            InputEvent::Wheel { delta },
        ]));
        self.refresh();
    }

    /// Taps the field in this row once, long after the tap before.
    fn tap_row(&mut self, row: i32) -> i32 {
        self.time += 1_000_000_000;
        self.tap(390.0, ROW * (row as f32 + 0.5))
    }

    fn places(&mut self, connection: i32) -> Places {
        let bytes = self.host.read(connection, wire::PLACES, 0, 0);
        let bytes = bytes.expect("the places");
        let words = bytes.as_chunks().0.iter();
        let words: Vec<_> = words.map(|word| i32::from_ne_bytes(*word)).collect();
        let edge = |at: usize| f32::from_bits(words[at] as u32);
        let rect = |at| Rect::new(edge(at), edge(at + 1), edge(at + 2), edge(at + 3));
        let mark = (8..words.len()).step_by(6).map(|at| {
            let character = char::from_u32(words[at] as u32);
            (character.expect("a character"), words[at + 1], rect(at + 2))
        });
        Places {
            selection: (words[0], words[1]),
            caret: (words[3], rect(4)),
            mark: mark.collect(),
        }
    }

    fn text(&mut self, connection: i32, what: i32, a: i32, b: i32) -> Option<Text> {
        let bytes = self.host.read(connection, what, a, b)?;
        let (numbers, units) = bytes.split_at(20);
        let numbers: Vec<_> = numbers
            .as_chunks()
            .0
            .iter()
            .map(|bytes| i32::from_ne_bytes(*bytes))
            .collect();
        let units: Vec<_> = units
            .as_chunks()
            .0
            .iter()
            .map(|bytes| u16::from_ne_bytes(*bytes))
            .collect();
        Some(Text {
            start: numbers[0],
            state: [numbers[1], numbers[2], numbers[3], numbers[4]],
            text: String::from_utf16(&units).expect("whole characters"),
        })
    }
}

/// A field one row high.
fn field(value: &RwSignal<String>) -> Element<TextInput> {
    text_input(value.clone()).height(px(ROW / SCALE))
}

fn values<const COUNT: usize>(texts: [&str; COUNT]) -> [RwSignal<String>; COUNT] {
    texts.map(|text| RwSignal::new(String::from(text)))
}

/// Picks numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }

    /// Picks a text. A `plain` one holds no character of several parts.
    fn piece(&mut self, plain: bool) -> String {
        const PIECES: [&str; 20] = [
            "a",
            "the",
            "it's",
            " ",
            ". ",
            "\n",
            "42",
            "",
            "かな",
            "漢字",
            "한",
            "שלום",
            "😀",
            "👍🏽",
            "👨\u{200d}👩\u{200d}👧",
            "🇳🇵",
            "1\u{fe0f}\u{20e3}",
            "e\u{301}",
            "\u{301}",
            "नि",
        ];
        let kinds = if plain { 12 } else { PIECES.len() };
        let many = if self.roll(10) < 7 {
            1
        } else {
            1 + self.roll(3)
        };
        (0..many).map(|_| PIECES[self.roll(kinds)]).collect()
    }

    /// An offset that is sometimes outside the text and may cut a character.
    fn offset(&mut self, len: i32) -> i32 {
        match self.roll(20) {
            0 => len + 1 + self.roll(3) as i32,
            1 => 0,
            2..5 => len,
            _ => self.roll(len as usize + 1) as i32,
        }
    }

    fn caret(&mut self) -> i32 {
        match self.roll(20) {
            0..14 => 1,
            14..16 => 0,
            _ => self.roll(9) as i32 - 4,
        }
    }
}

#[test]
fn random_calls_leave_what_androids_own_field_holds() {
    for seed in 1..=250 {
        let most = (seed % 5 > 2).then_some(seed as usize % 9);
        let (mut phone, value, mut connection) = Phone::limited("", true, most);
        let mut field = Field::default();
        field.most = most;
        let mut dice = Dice(seed * 0x9e37_79b9);
        let mut open = 0;
        let mut said = field.state();
        for step in 0..40 {
            let len = field.units();
            let [a, b] = [dice.offset(len), dice.offset(len)];
            let [near, far] = [dice.roll(4) as i32, dice.roll(4) as i32];
            let (piece, caret) = (dice.piece(most.is_some()), dice.caret());
            let what = dice.roll(100);
            let place = format!("seed {seed}, step {step}, call {what}");
            match what {
                0..20 => {
                    phone.write(connection, wire::COMMIT, &piece, caret);
                    field.commit(&piece, caret);
                }
                20..45 => {
                    phone.write(connection, wire::COMPOSE, &piece, caret);
                    field.compose(&piece, caret);
                }
                45..50 => {
                    phone.call(connection, wire::FINISH_MARK, 0, 0);
                    field.finish();
                }
                50..56 => {
                    phone.call(connection, wire::REGION, a, b);
                    field.region(a, b);
                }
                56..64 => {
                    phone.call(connection, wire::SELECT, a, b);
                    field.select(a, b);
                }
                64..70 => {
                    phone.call(connection, wire::DELETE, near, far);
                    field.delete(near, far);
                }
                70..75 => {
                    phone.call(connection, wire::DELETE_POINTS, near, far);
                    field.delete_points(near as usize, far as usize);
                }
                75..80 => {
                    phone.replace(connection, wire::REPLACE, (a, b), &piece, caret);
                    field.replace(a, b, &piece, caret);
                }
                80..84 => {
                    assert!(phone.call(connection, wire::BATCH, 0, 0));
                    open += 1;
                }
                84..90 if open > 0 => {
                    open -= 1;
                    let more = phone.call(connection, wire::BATCH_END, 0, 0);
                    assert_eq!(more, open > 0, "{place}");
                }
                90..93 => {
                    assert!(phone.key(29, 0, Some('k')));
                    field.key('k');
                }
                93..95 => {
                    phone.connect();
                }
                95..97 if open == 0 => {
                    value.set(piece.clone());
                    phone.refresh();
                    let made = phone.connect();
                    phone.call(connection, wire::CLOSE_CONNECTION, 0, 0);
                    connection = made;
                    phone.call(connection, wire::SELECT, 0, 0);
                    field.write(&piece);
                    said = field.state();
                }
                _ => {
                    phone.refresh();
                }
            }
            let state = field.state();
            assert_eq!(value.get(), field.text(), "{place}");
            assert!(!phone.asks(wire::BEGIN), "{place}");
            if open == 0 {
                assert_eq!(phone.told(), state, "{place}");
            }
            if what < 90 {
                let news = open == 0 && said != state;
                assert_eq!(phone.asks(wire::SELECTION), news, "{place}");
            }
            if open == 0 {
                said = state;
            }
            let (a, b) = (dice.roll(8) as i32, dice.roll(8) as i32);
            for (what, a, b, wanted) in [
                (wire::BEFORE, a, 0, field.before(a)),
                (wire::AFTER, b, 0, field.after(b)),
                (wire::SELECTED, 0, 0, field.around(0, 0)),
                (wire::AROUND, a, b, field.around(a, b)),
            ] {
                let answer = phone.text(connection, what, a, b).expect("the text");
                let start = state[0].min(state[1]) - field.before(a).encode_utf16().count() as i32;
                assert_eq!(answer.state, state, "{place}");
                assert_eq!(answer.text, wanted, "{place}, question {what} {a} {b}");
                if what == wire::AROUND {
                    assert_eq!(answer.start, start, "{place}");
                }
            }
        }
    }
}

#[test]
fn a_connection_counts_until_it_is_closed() {
    let (mut phone, value, first) = Phone::typing("", false);
    phone.write(first, wire::COMPOSE, "on", 1);
    let second = phone.connect();
    assert_ne!(first, second);
    assert_eq!(phone.told(), [2, 2, 0, 2], "connecting changes nothing");
    assert!(phone.write(first, wire::COMPOSE, "one", 1));
    assert!(phone.write(second, wire::COMPOSE, "ones", 1));
    assert!(phone.write(first, wire::COMMIT, "one ", 1));
    assert_eq!(value.get(), "one ");
    phone.call(first, wire::CLOSE_CONNECTION, 0, 0);
    assert!(!phone.write(first, wire::COMMIT, "lost", 1));
    assert_eq!(phone.text(first, wire::BEFORE, 9, 0), None);
    assert!(phone.write(second, wire::COMMIT, "two", 1));
    assert_eq!(value.get(), "one two");
}

#[test]
fn closing_a_connection_keeps_the_marked_text() {
    let (mut phone, value, connection) = Phone::typing("", false);
    phone.write(connection, wire::COMPOSE, "word", 1);
    phone.call(connection, wire::CLOSE_CONNECTION, 0, 0);
    assert_eq!(phone.told(), [4, 4, -1, -1]);
    assert_eq!(value.get(), "word");
}

#[test]
fn a_connection_does_nothing_once_its_field_lost_the_focus() {
    let [a, b] = values(["", ""]);
    let done = Rc::new(Cell::new(0));
    let (fields, count) = ([a.clone(), b.clone()], Rc::clone(&done));
    let mut phone = Phone::new(move || {
        let count = Rc::clone(&count);
        let second = field(&fields[1]).on_key(move |event| {
            count.set(count.get() + i32::from(event.key == Key::Enter));
            Handled::Yes
        });
        vec![field(&fields[0]).into_any(), second.into_any()]
    });
    phone.tap_row(0);
    let first = phone.connect();
    phone.write(first, wire::COMPOSE, "a", 1);
    assert_ne!(phone.tap_row(1) & wire::BEGIN, 0);
    LOG.take();
    assert!(!phone.write(first, wire::COMMIT, "secret", 1));
    assert!(!phone.call(first, wire::ACTION, wire::DONE, 0));
    assert_eq!((a.get(), b.get(), done.get()), ("a".into(), "".into(), 0));
    let log = LOG.take();
    let refused = log.iter().filter(|line| line.contains("lost the focus"));
    assert_eq!(refused.count(), if cfg!(debug_assertions) { 2 } else { 0 });
    assert!(!log.iter().any(|line| line.contains("secret")));
    let second = phone.connect();
    assert!(phone.write(second, wire::COMMIT, "b", 1));
    assert_eq!(b.get(), "b");
}

#[test]
fn the_keyboard_begins_again_once_after_the_app_writes() {
    let (mut phone, value, connection) = Phone::typing("one", false);
    phone.write(connection, wire::COMPOSE, " tw", 1);
    value.set("three".into());
    let asked = phone.refresh();
    assert_ne!(asked & wire::BEGIN, 0);
    assert_eq!(phone.refresh() & (wire::BEGIN | wire::SELECTION), 0);
    let [_, caret, mark, _] = phone.told();
    assert_eq!(mark, -1);
    let connection = phone.connect();
    assert!(phone.write(connection, wire::COMMIT, "X", 1));
    let mut wanted = String::from("three");
    wanted.insert(caret as usize, 'X');
    assert_eq!(value.get(), wanted);
}

#[test]
fn an_edit_meets_what_the_app_wrote_just_before_it() {
    let (mut phone, value, connection) = Phone::typing("one", false);
    value.set("three".into());
    let read = phone
        .text(connection, wire::AROUND, 50, 50)
        .expect("the text");
    assert_eq!(read.text, "three");
    assert!(phone.write(connection, wire::COMMIT, "X", 1));
    assert!(phone.asks(wire::BEGIN));
    let mut wanted = String::from("three");
    wanted.insert(read.state[1] as usize, 'X');
    assert_eq!(value.get(), wanted);
    assert_eq!(phone.refresh() & wire::BEGIN, 0);
}

#[test]
fn a_filter_of_the_app_reaches_the_keyboard_once() {
    let [value] = values([""]);
    let bound = value.clone();
    let mut phone = Phone::new(move || {
        let digits = bound.clone();
        let filter = RenderEffect::new(move || {
            let text = digits.get();
            let kept: String = text.chars().filter(char::is_ascii_digit).collect();
            if kept != text {
                digits.set(kept);
            }
        });
        vec![
            field(&bound)
                .on_key(move |_| {
                    let _ = &filter;
                    Handled::No
                })
                .into_any(),
        ]
    });
    phone.tap_row(0);
    let connection = phone.connect();
    phone.write(connection, wire::COMMIT, "4", 1);
    assert!(!phone.asks(wire::BEGIN));
    phone.write(connection, wire::COMMIT, "x", 1);
    assert!(phone.asks(wire::BEGIN));
    assert_eq!(phone.told(), [1, 1, -1, -1]);
    assert_eq!(phone.refresh() & (wire::BEGIN | wire::SELECTION), 0);
    phone.write(connection, wire::COMMIT, "2", 1);
    assert_eq!(value.get(), "42");
}

#[test]
fn a_batch_is_one_step_to_undo_and_one_report() {
    let (mut phone, value, connection) = Phone::typing("", false);
    phone.write(connection, wire::COMMIT, "say ", 1);
    phone.write(connection, wire::COMMIT, "teh", 1);
    phone.call(connection, wire::BATCH, 0, 0);
    phone.call(connection, wire::DELETE, 3, 0);
    assert!(!phone.asks(wire::SELECTION));
    phone.write(connection, wire::COMMIT, "the ", 1);
    assert!(!phone.asks(wire::SELECTION));
    assert_eq!(value.get(), "say the ");
    phone.call(connection, wire::BATCH_END, 0, 0);
    assert!(phone.asks(wire::SELECTION));
    assert_eq!(phone.told(), [8, 8, -1, -1]);
    phone.key(54, 0x1000, Some('z'));
    assert_eq!(value.get(), "say teh");
}

#[test]
fn the_action_key_finds_the_word_before_it_in_the_value() {
    let [value] = values([""]);
    let heard = Rc::new(RefCell::new(None));
    let (bound, seen) = (value.clone(), Rc::clone(&heard));
    let mut phone = Phone::new(move || {
        let (value, seen) = (bound.clone(), Rc::clone(&seen));
        vec![
            field(&bound)
                .on_key(move |event| {
                    if event.pressed && event.key == Key::Enter {
                        seen.replace(Some(value.get()));
                        return Handled::Yes;
                    }
                    Handled::No
                })
                .into_any(),
        ]
    });
    phone.tap_row(0);
    let connection = phone.connect();
    phone.write(connection, wire::COMPOSE, "wor", 1);
    phone.write(connection, wire::COMMIT, "word", 1);
    assert!(phone.call(connection, wire::ACTION, wire::DONE, 0));
    assert_eq!(heard.take().as_deref(), Some("word"));
    assert!(phone.asks(wire::HIDE));
}

#[test]
fn next_goes_to_the_next_field_and_the_last_one_is_done() {
    let [a, b] = values(["", ""]);
    let fields = [a.clone(), b.clone()];
    let mut phone = Phone::new(move || {
        let button = panel().focusable().height(px(ROW / SCALE));
        vec![
            field(&fields[0]).into_any(),
            button.into_any(),
            field(&fields[1]).into_any(),
        ]
    });
    phone.tap_row(0);
    let first = phone.connect();
    assert_eq!(phone.header(wire::ACTION_KEY), wire::NEXT);
    phone.write(first, wire::COMMIT, "a", 1);
    phone.call(first, wire::ACTION, wire::NEXT, 0);
    let asked = phone.header(wire::REQUESTS) | phone.refresh();
    assert_ne!(asked & wire::BEGIN, 0);
    assert_eq!(asked & wire::HIDE, 0);
    let second = phone.connect();
    assert_eq!(phone.header(wire::ACTION_KEY), wire::DONE);
    phone.write(second, wire::COMMIT, "b", 1);
    assert_eq!((a.get(), b.get()), ("a".into(), "b".into()));
}

#[test]
fn the_last_field_of_a_dialog_is_done() {
    let [a, b, c] = values(["", "", ""]);
    let mut phone = Phone::new(move || {
        let dialog = panel()
            .column()
            .trap_focus()
            .child(field(&a))
            .child(field(&b));
        vec![dialog.into_any(), field(&c).into_any()]
    });
    phone.tap_row(0);
    phone.connect();
    assert_eq!(phone.header(wire::ACTION_KEY), wire::NEXT);
    phone.tap_row(1);
    phone.connect();
    assert_eq!(phone.header(wire::ACTION_KEY), wire::DONE);
}

#[test]
fn each_purpose_asks_for_its_keyboard_and_takes_any_text() {
    let texts = values(["", "", "", "", "", ""]);
    let fields = texts.clone();
    let mut phone = Phone::new(move || {
        let area = text_area(fields[5].clone()).height(px(ROW / SCALE));
        vec![
            field(&fields[0]).purpose(ImePurpose::Number).into_any(),
            field(&fields[1]).purpose(ImePurpose::Email).into_any(),
            field(&fields[2]).purpose(ImePurpose::Phone).into_any(),
            field(&fields[3]).purpose(ImePurpose::Url).into_any(),
            field(&fields[4]).into_any(),
            area.into_any(),
        ]
    });
    let kinds = [
        wire::NUMBER,
        wire::EMAIL,
        wire::PHONE,
        wire::URL,
        wire::PLAIN,
        wire::PLAIN | wire::LINES,
    ];
    for (row, kind) in kinds.into_iter().enumerate() {
        let asked = phone.tap_row(row as i32);
        assert_eq!(phone.header(wire::KIND), kind);
        assert!(asked & wire::BEGIN != 0 && asked & wire::SHOW != 0);
        let connection = phone.connect();
        phone.write(connection, wire::COMMIT, "a 1é", 1);
        assert_eq!(texts[row].get(), "a 1é");
    }
}

#[test]
fn kana_become_kanji_and_a_cancelled_word_leaves_nothing() {
    let (mut phone, value, connection) = Phone::typing("前", false);
    for text in ["に", "にほ", "にほn", "にほん"] {
        phone.write(connection, wire::COMPOSE, text, 1);
    }
    assert_eq!(phone.told(), [4, 4, 1, 4]);
    phone.write(connection, wire::COMPOSE, "日本", 1);
    phone.write(connection, wire::COMMIT, "日本", 1);
    assert_eq!(phone.told(), [3, 3, -1, -1]);
    phone.write(connection, wire::COMPOSE, "ご", 1);
    phone.write(connection, wire::COMPOSE, "", 1);
    assert_eq!(phone.told(), [3, 3, -1, -1]);
    assert_eq!(value.get(), "前日本");
}

#[test]
fn marked_old_text_stays_or_goes_as_the_keyboard_says() {
    let (mut phone, value, connection) = Phone::typing("one two", false);
    phone.call(connection, wire::REGION, 4, 7);
    assert_eq!(phone.told(), [7, 7, 4, 7]);
    phone.call(connection, wire::FINISH_MARK, 0, 0);
    assert_eq!((phone.told()[2], value.get()), (-1, "one two".into()));
    phone.call(connection, wire::REGION, 4, 7);
    phone.write(connection, wire::COMPOSE, "", 1);
    assert_eq!(value.get(), "one ");
}

/// The calls that keyboards made while somebody wrote, and what it left.
#[test]
fn what_keyboards_really_send_leaves_the_text_that_was_meant() {
    use wire::{BATCH, BATCH_END, COMMIT, COMPOSE, DELETE, REGION};
    type Step = (i32, (i32, i32), &'static str);
    let scripts: [(&str, &[Step], &str); 7] = [
        (
            "autocorrect",
            &[
                (COMPOSE, (0, 0), "t"),
                (COMPOSE, (0, 0), "te"),
                (COMPOSE, (0, 0), "teh"),
                (BATCH, (0, 0), ""),
                (COMMIT, (0, 0), "the"),
                (COMMIT, (0, 0), " "),
                (BATCH_END, (0, 0), ""),
            ],
            "the ",
        ),
        (
            "a suggestion for an old word",
            &[
                (COMMIT, (0, 0), "a wrod"),
                (REGION, (2, 6), ""),
                (BATCH, (0, 0), ""),
                (COMMIT, (0, 0), "word"),
                (COMMIT, (0, 0), " "),
                (BATCH_END, (0, 0), ""),
            ],
            "a word ",
        ),
        (
            "gliding, which puts the space before the word",
            &[
                (COMPOSE, (0, 0), "hello"),
                (BATCH, (0, 0), ""),
                (COMMIT, (0, 0), "hello"),
                (COMMIT, (0, 0), " "),
                (COMPOSE, (0, 0), "world"),
                (BATCH_END, (0, 0), ""),
                (DELETE, (0, 0), ""),
                (COMMIT, (0, 0), "word"),
            ],
            "hello word",
        ),
        (
            "speech, which grows and is corrected",
            &[
                (COMPOSE, (0, 0), "I scream"),
                (COMPOSE, (0, 0), "ice cream"),
                (COMPOSE, (0, 0), "ice cream, please"),
                (COMMIT, (0, 0), "Ice cream, please."),
            ],
            "Ice cream, please.",
        ),
        (
            "Hangul, whose last sound moves on",
            &[
                (COMPOSE, (0, 0), "ㅎ"),
                (COMPOSE, (0, 0), "하"),
                (COMPOSE, (0, 0), "한"),
                (BATCH, (0, 0), ""),
                (COMMIT, (0, 0), "하"),
                (COMPOSE, (0, 0), "나"),
                (BATCH_END, (0, 0), ""),
                (COMMIT, (0, 0), "나"),
            ],
            "하나",
        ),
        (
            "Vietnamese, which rewrites the letters before the caret",
            &[
                (COMMIT, (0, 0), "v"),
                (COMMIT, (0, 0), "i"),
                (COMMIT, (0, 0), "e"),
                (BATCH, (0, 0), ""),
                (DELETE, (1, 0), ""),
                (COMMIT, (0, 0), "ê"),
                (BATCH_END, (0, 0), ""),
                (COMMIT, (0, 0), "t"),
                (BATCH, (0, 0), ""),
                (DELETE, (2, 0), ""),
                (COMMIT, (0, 0), "ệt"),
                (BATCH_END, (0, 0), ""),
            ],
            "việt",
        ),
        (
            "emoji, which are deleted by their units",
            &[
                (COMMIT, (0, 0), "a👍🏽"),
                (COMMIT, (0, 0), "👨\u{200d}👩\u{200d}👧"),
                (DELETE, (8, 0), ""),
                (DELETE, (4, 0), ""),
                (COMMIT, (0, 0), "🇳🇵"),
            ],
            "a🇳🇵",
        ),
    ];
    for (name, steps, wanted) in scripts {
        for area in [false, true] {
            let (mut phone, value, connection) = Phone::typing("", area);
            for &(what, range, text) in steps {
                phone.replace(connection, what, range, text, 1);
                assert!(!phone.asks(wire::BEGIN), "{name}");
                phone.refresh();
            }
            assert_eq!(value.get(), wanted, "{name}");
            let end = wanted.encode_utf16().count() as i32;
            assert_eq!(phone.told(), [end, end, -1, -1], "{name}");
        }
    }
}

#[test]
fn a_key_with_shift_selects_like_a_shift_key_that_is_held() {
    const SHIFT: i32 = 59;
    const LEFT: i32 = 21;
    const RIGHT: i32 = 22;
    const DOWN: i32 = 20;
    const HOME: i32 = 122;
    const END: i32 = 123;
    let texts: [Vec<&str>; 3] = [
        "one two three four five six seven eight nine ten eleven twelve"
            .split("")
            .collect(),
        vec!["a", "👍🏽", "b", "👨\u{200d}👩\u{200d}👧", "e\u{301}", "c"],
        "שלום עולם 😀 אב".split("").collect(),
    ];
    for characters in texts {
        let text = characters.concat();
        let [forward, back] = match text.starts_with('ש') {
            true => [LEFT, RIGHT],
            false => [RIGHT, LEFT],
        };
        let text = text.as_str();
        let mut end = 0;
        let mut whole = vec![0];
        for character in characters {
            end += character.encode_utf16().count() as i32;
            whole.push(end);
        }
        for (from, keys) in [
            (0, [forward, forward, forward, DOWN, END]),
            (end, [back, back, back, back, HOME]),
        ] {
            let mut runs = [false, true].map(|held| {
                let (mut phone, _, connection) = Phone::typing(text, true);
                phone.call(connection, wire::SELECT, from, from);
                let mut told = Vec::new();
                if held {
                    phone.host.key(1, 0, 0, SHIFT, 1, 0);
                }
                for key in keys {
                    phone.key(key, i32::from(!held), None);
                    let [anchor, caret, ..] = phone.told();
                    assert_eq!(anchor, from, "{text}");
                    assert!(whole.contains(&caret), "{text}: {caret}");
                    told.push(caret);
                }
                if held {
                    phone.host.key(1, 0, wire::KEY_UP, SHIFT, 0, 0);
                }
                phone.key(LEFT, 0, None);
                let [anchor, caret, ..] = phone.told();
                assert_eq!(anchor, caret, "without shift the selection ends");
                told
            });
            runs[0].dedup();
            runs[1].dedup();
            assert_eq!(runs[0], runs[1], "{text}");
            assert!(runs[0].len() > 2, "{text}: {:?}", runs[0]);
        }
    }
}

#[test]
fn a_selection_goes_both_ways_and_a_delete_key_removes_it() {
    let text = "one 😀 two שלום three four five six seven";
    let units = text.encode_utf16().count() as i32;
    for ends in [[4, 12], [12, 4], [0, units], [units, 0]] {
        let (mut phone, value, connection) = Phone::typing(text, true);
        assert!(phone.call(connection, wire::SELECT, ends[0], ends[1]));
        assert_eq!(phone.told()[..2], ends);
        let [low, high] = [ends[0].min(ends[1]), ends[0].max(ends[1])];
        assert!(phone.key(67, 0, None));
        assert_eq!(phone.told(), [low, low, -1, -1]);
        let kept: Vec<_> = text.encode_utf16().collect();
        let kept = [&kept[..low as usize], &kept[high as usize..]].concat();
        assert_eq!(value.get().encode_utf16().collect::<Vec<_>>(), kept);
    }
    let (mut phone, value, connection) = Phone::typing(text, true);
    phone.call(connection, wire::SELECT_ALL, 0, 0);
    assert_eq!(phone.told(), [0, units, -1, -1]);
    phone.write(connection, wire::COMMIT, "new", 1);
    assert_eq!(value.get(), "new");
}

#[test]
fn control_moves_by_word_and_a_key_without_a_name_stays_with_android() {
    let (mut phone, _, _) = Phone::typing("one two three", false);
    assert!(phone.key(21, 0x1000, None));
    assert_eq!(phone.told(), [8, 8, -1, -1]);
    assert!(phone.key(21, 0x1001, None));
    assert_eq!(phone.told(), [8, 4, -1, -1]);
    assert!(!phone.key(24, 0, None), "the key for the volume");
    assert_eq!(phone.told(), [8, 4, -1, -1]);
}

#[test]
fn a_field_that_keeps_its_text_gives_none_of_it() {
    let [value] = values(["ab😀"]);
    let masked = RwSignal::new(true);
    let (bound, masks) = (value.clone(), masked.clone());
    let mut phone = Phone::new(move || {
        let masks = masks.clone();
        vec![field(&bound).password(move || masks.get()).into_any()]
    });
    phone.tap_row(0);
    assert_eq!(phone.header(wire::KIND), wire::PASSWORD);
    let mut connection = phone.connect();
    phone.call(connection, wire::SELECT, 4, 4);
    for (kind, left) in [(wire::PASSWORD, "ab"), (wire::PLAIN | wire::SECRET, "a")] {
        assert_eq!(phone.header(wire::KIND), kind);
        for what in [wire::BEFORE, wire::AFTER, wire::SELECTED, wire::AROUND] {
            assert_eq!(phone.text(connection, what, 9, 9), None);
        }
        phone.call(connection, wire::DELETE, 1, 0);
        assert_eq!(value.get(), left);
        masked.set(false);
        assert_eq!(phone.refresh() & wire::BEGIN != 0, kind == wire::PASSWORD);
        if kind == wire::PASSWORD {
            connection = phone.connect();
        }
    }
    phone.call(connection, wire::SELECT_ALL, 0, 0);
    assert!(phone.write(connection, wire::COMMIT, "new", 1));
    assert_eq!(value.get(), "new");
}

#[test]
fn a_field_that_becomes_a_secret_gives_no_more_text() {
    let editor = TestEditor::new("open");
    let shown = editor.clone();
    let mut phone = Phone::new(move || vec![shown.element().into_any()]);
    phone.tap(10.0, 10.0);
    let connection = phone.connect();
    let text = |phone: &mut Phone, connection| phone.text(connection, wire::BEFORE, 9, 0);
    assert_eq!(text(&mut phone, connection).unwrap().text, "open");

    editor.set_sensitive(true);
    editor.write("hidden");
    assert_eq!(text(&mut phone, connection), None);
    assert!(
        phone.refresh() & wire::BEGIN != 0,
        "the keyboard starts over"
    );
    assert_eq!(phone.header(wire::KIND), wire::PLAIN | wire::SECRET);
    let connection = phone.connect();
    assert_eq!(text(&mut phone, connection), None);
}

#[test]
fn a_window_without_the_focus_keeps_the_word_and_the_connection() {
    let (mut phone, value, connection) = Phone::typing("", false);
    phone.write(connection, wire::COMPOSE, "wor", 1);
    for focused in [false, true] {
        phone.host.focus(1, focused);
        let asked = phone.header(wire::REQUESTS) | phone.refresh();
        assert_eq!(asked & (wire::BEGIN | wire::HIDE | wire::SELECTION), 0);
        assert_eq!(phone.told(), [3, 3, 0, 3]);
    }
    phone.write(connection, wire::COMPOSE, "word", 1);
    assert_eq!(value.get(), "word");
}

#[test]
fn a_change_of_the_language_keeps_the_word_and_the_connection() {
    let (mut phone, value, connection) = Phone::typing("hello ", false);
    phone
        .host
        .app
        .as_mut()
        .expect("the app runs")
        .app()
        .set_languages(["en", "ar"]);
    phone.write(connection, wire::COMPOSE, "wor", 1);
    phone.refresh();
    phone.host.locale("ar-EG,en-US", "ar-EG", true, None);
    phone.write(connection, wire::COMPOSE, "world", 1);
    phone.refresh();
    assert_eq!(value.get(), "hello world");
    assert_eq!(phone.told(), [11, 11, 6, 11]);
    phone.write(connection, wire::COMMIT, "word", 1);
    phone.refresh();
    assert_eq!(value.get(), "hello word");
}

#[test]
fn a_new_view_goes_on_with_the_same_field() {
    let (mut phone, value, old) = Phone::typing("", false);
    phone.write(old, wire::COMMIT, "one ", 1);
    phone.host.create(2, 0, 0, SCALE);
    assert!(phone.asks(wire::BEGIN));
    assert_eq!(phone.header(wire::KIND), wire::PLAIN);
    phone.host.started(2);
    phone.host.connect(2);
    let new = phone.header(wire::CONNECTION);
    assert!(new > old);
    assert!(!phone.write(old, wire::COMMIT, "lost", 1));
    assert!(phone.write(new, wire::COMMIT, "two", 1));
    assert_eq!(value.get(), "one two");
}

#[test]
fn the_keyboard_shows_for_a_tap_in_the_field_and_hides_without_one() {
    let [value] = values(["text"]);
    let mut phone = Phone::new(move || {
        let button = panel().focusable().height(px(ROW / SCALE));
        vec![field(&value).into_any(), button.into_any()]
    });
    assert_ne!(phone.tap_row(0) & wire::SHOW, 0);
    assert_eq!(phone.refresh() & wire::SHOW, 0);
    assert_ne!(phone.tap_row(0) & wire::SHOW, 0, "it was hidden meanwhile");
    phone.time += 1_000_000_000;
    phone.finger(wire::DOWN, 390.0, 20.0);
    phone.finger(wire::MOVE, 100.0, 20.0);
    phone.finger(wire::UP, 100.0, 20.0);
    assert!(!phone.asks(wire::SHOW), "a drag is no tap");
    let asked = phone.tap_row(1);
    assert_ne!(asked & wire::HIDE, 0);
    assert_eq!(phone.header(wire::KIND), 0);
}

#[test]
fn a_connection_hears_of_new_text_and_of_new_places() {
    let (mut phone, _, connection) = Phone::typing("", false);
    phone.write(connection, wire::COMMIT, "a", 1);
    assert_eq!(phone.refresh() & (wire::TEXT | wire::CARET), 0);
    phone.call(connection, wire::WATCH_TEXT, 1, 0);
    phone.call(connection, wire::WATCH_PLACES, 2, 0);
    phone.refresh();
    phone.write(connection, wire::COMPOSE, "b", 1);
    assert!(phone.asks(wire::TEXT) && !phone.asks(wire::CARET));
    assert_ne!(phone.refresh() & wire::CARET, 0);
    let places = phone.places(connection);
    let (caret, mark) = (places.caret.1, places.mark[0]);
    assert_eq!((places.selection, mark.0), ((2, 2), 'b'));
    assert!(caret.x0 >= mark.2.x1 - 1.0 && caret.y1 > caret.y0);
    assert_eq!(phone.refresh() & wire::CARET, 0, "nothing moved");
    let other = phone.connect();
    phone.call(connection, wire::CLOSE_CONNECTION, 0, 0);
    phone.refresh();
    phone.write(other, wire::COMMIT, "c", 1);
    let asked = phone.header(wire::REQUESTS) | phone.refresh();
    assert_eq!(asked & (wire::TEXT | wire::CARET), 0);
    phone.call(other, wire::WATCH_PLACES, 1, 0);
    let asked = phone.header(wire::REQUESTS) | phone.refresh();
    assert_ne!(asked & wire::CARET, 0, "once");
}

#[test]
fn a_handler_that_takes_long_is_told_without_the_text() {
    let [value] = values([""]);
    let bound = value.clone();
    let mut phone = Phone::new(move || {
        let slow = bound.clone();
        RenderEffect::new(move || {
            if slow.get() == "secret" {
                thread::sleep(Duration::from_millis(30));
            }
        });
        vec![field(&bound).into_any()]
    });
    phone.tap_row(0);
    let connection = phone.connect();
    LOG.take();
    phone.write(connection, wire::COMMIT, "secret", 1);
    let log = LOG.take();
    let told = log
        .iter()
        .any(|line| line.contains("kept the keyboard waiting"));
    assert_eq!(told, cfg!(debug_assertions));
    assert!(!log.iter().any(|line| line.contains("secret")));
}

#[test]
fn a_key_of_a_connection_does_nothing_once_its_field_lost_the_focus() {
    let [a, b] = values(["one", "two"]);
    let fields = [a.clone(), b.clone()];
    let mut phone = Phone::new(move || fields.iter().map(|text| field(text).into_any()).collect());
    phone.tap_row(0);
    let first = phone.connect();
    phone.tap_row(1);
    let second = phone.connect();
    assert!(!phone.send_key(first, DELETE_KEY, 0));
    assert_eq!((a.get(), b.get()), ("one".into(), "two".into()));
    assert!(phone.send_key(second, DELETE_KEY, 0));
    assert_eq!(b.get(), "tw");
}

#[test]
fn a_key_meets_what_the_app_wrote_just_before_it() {
    let (mut phone, value, connection) = Phone::typing("abc", false);
    value.set("XYZ".into());
    assert!(phone.send_key(connection, DELETE_KEY, 0));
    assert_eq!(value.get(), "XY");
}

#[test]
fn an_empty_range_inside_a_character_marks_and_replaces_nothing() {
    let (mut phone, value, connection) = Phone::typing("😀", false);
    phone.call(connection, wire::REGION, 1, 1);
    assert_eq!(phone.told(), [2, 2, -1, -1]);
    phone.replace(connection, wire::REPLACE, (1, 1), "x", 1);
    assert_eq!(value.get(), "x😀");
}

#[test]
fn a_long_answer_is_cut_around_the_caret() {
    const MOST: usize = 1 << 16;
    let text = "Words and 😀. ".repeat(20_000);
    let units: Vec<_> = text.encode_utf16().collect();
    let len = units.len() as i32;
    let (mut phone, _, connection) = Phone::typing(&text, true);
    for ends in [
        [0, len],
        [len, 0],
        [14, 200_000],
        [100_002, 100_002],
        [100_002, 140_000],
        [0, 5],
        [len, len],
    ] {
        phone.call(connection, wire::SELECT, ends[0], ends[1]);
        for asked in [1 << 15, i32::MAX] {
            let answer = phone.text(connection, wire::AROUND, asked, asked);
            let answer = answer.expect("the text");
            assert_eq!(answer.state[..2], ends);
            let (start, found) = (answer.start as usize, answer.text.encode_utf16());
            let found: Vec<_> = found.collect();
            assert!(found.len() <= MOST, "{} for {ends:?}", found.len());
            assert_eq!(found, units[start..start + found.len()]);
            let holds = |place: i32| (start..=start + found.len()).contains(&(place as usize));
            assert!(holds(ends[1]), "the caret of {ends:?}");
            assert!(holds(ends[0]) || ends[0].abs_diff(ends[1]) as usize > MOST - 4);
            assert!(found.len() >= MOST / 2 - 2, "{} for {ends:?}", found.len());
        }
    }
}

#[test]
fn a_held_shift_outlives_a_new_connection_and_not_the_field() {
    const SHIFT: i32 = 59;
    const LEFT: i32 = 21;
    let texts = values(["one", "two"]);
    let mut phone = Phone::new(move || texts.iter().map(|text| field(text).into_any()).collect());
    phone.tap_row(0);
    let connection = phone.connect();
    phone.send_key(connection, SHIFT, 0);
    phone.connect();
    phone.send_key(connection, LEFT, 0);
    assert_eq!(phone.told(), [3, 2, -1, -1]);
    phone.tap_row(1);
    let connection = phone.connect();
    phone.send_key(connection, LEFT, 0);
    assert_eq!(phone.told(), [2, 2, -1, -1]);
}

#[test]
fn a_batch_needs_the_field_too() {
    let texts = values(["", ""]);
    let shown = RwSignal::new(true);
    let shows = shown.clone();
    let mut phone = Phone::new(move || {
        let first = texts[0].clone();
        let shows = shows.clone();
        vec![
            show(move || shows.get(), move || field(&first).width(px(200.0))).into_any(),
            field(&texts[1]).into_any(),
        ]
    });
    phone.tap_row(0);
    let connection = phone.connect();
    assert_ne!(connection, 0);
    shown.set(false);
    assert!(!phone.call(connection, wire::BATCH, 0, 0));
}

#[test]
fn a_character_that_alt_types_is_no_shortcut() {
    const ALT: i32 = 58;
    let (mut phone, value, _) = Phone::typing("", false);
    phone.host.key(1, 0, 0, ALT, 0x22, 0);
    assert!(phone.key(45, 0x20 | wire::ALT_TYPED, Some('@')));
    assert_eq!(value.get(), "@");
    phone.key(45, 0x22, Some('q'));
    assert_eq!(value.get(), "@", "Alt that types nothing is held");
}

#[test]
fn a_secret_number_asks_for_digits_and_gives_none() {
    let [value] = values(["42"]);
    let mut phone = Phone::new(move || {
        let number = field(&value).purpose(ImePurpose::Number);
        vec![number.sensitive(true).into_any()]
    });
    phone.tap_row(0);
    assert_eq!(phone.header(wire::KIND), wire::NUMBER | wire::SECRET);
    let connection = phone.connect();
    assert_eq!(phone.text(connection, wire::BEFORE, 9, 0), None);
}

#[test]
fn a_new_view_keeps_the_word_that_was_begun() {
    let (mut phone, value, old) = Phone::typing("", false);
    phone.write(old, wire::COMPOSE, "hel", 1);
    phone.host.create(2, 0, 0, SCALE);
    assert_eq!(phone.told(), [3, 3, -1, -1]);
    phone.call(old, wire::CLOSE_CONNECTION, 0, 0);
    phone.host.started(2);
    phone.host.connect(2);
    let new = phone.header(wire::CONNECTION);
    phone.write(new, wire::COMMIT, "x", 1);
    assert_eq!(value.get(), "helx");
}

#[test]
fn a_batch_that_never_ends_keeps_no_keyboard_away() {
    let (mut phone, value, connection) = Phone::typing("one", false);
    phone.call(connection, wire::BATCH, 0, 0);
    assert_ne!(phone.tap_row(0) & wire::SHOW, 0);
    value.set("two".into());
    phone.write(connection, wire::COMMIT, "", 1);
    assert!(!phone.asks(wire::BEGIN), "the batch may still end");
    assert_ne!(phone.refresh() & wire::BEGIN, 0);
    phone.call(connection, wire::ACTION, wire::DONE, 0);
    assert!(phone.asks(wire::HIDE));
}

#[test]
fn a_request_of_a_lost_field_leaves_the_caret_with_the_focused_one() {
    let texts = values(["", ""]);
    let mut phone = Phone::new(move || texts.iter().map(|text| field(text).into_any()).collect());
    phone.tap_row(0);
    let first = phone.connect();
    phone.tap_row(1);
    let second = phone.connect();
    phone.call(second, wire::WATCH_PLACES, 2, 0);
    phone.refresh();
    assert!(!phone.call(first, wire::WATCH_PLACES, 1, 0));
    phone.write(second, wire::COMMIT, "a", 1);
    assert_ne!(phone.refresh() & wire::CARET, 0);
    let (caret, own) = (phone.places(0).caret, phone.places(second).caret);
    assert_eq!(caret, own);
    assert_eq!(
        phone.text(0, wire::BEFORE, 9, 0).expect("the text").text,
        "a"
    );
}

#[test]
fn places_say_what_shows_and_which_way_it_reads() {
    const SHOWS: i32 = 1;
    const HIDDEN: i32 = 2;
    const RTL: i32 = 4;
    let (mut phone, _, connection) = Phone::typing("one ", false);
    phone.write(connection, wire::COMPOSE, "אב", 1);
    phone.refresh();
    let places = phone.places(connection);
    assert_eq!(places.caret.0, SHOWS);
    let flags: Vec<_> = places.mark.iter().map(|mark| mark.1).collect();
    assert_eq!(flags, [SHOWS | RTL, SHOWS | RTL]);

    let (mut phone, _, connection) = Phone::typing(&"line\n".repeat(50), true);
    phone.call(connection, wire::REGION, 0, 4);
    phone.refresh();
    let places = phone.places(connection);
    assert_eq!(places.caret.0, SHOWS);
    assert!(places.mark.iter().all(|mark| mark.1 == HIDDEN));
    phone.call(connection, wire::REGION, 245, 249);
    phone.scroll_up();
    let places = phone.places(connection);
    assert_eq!(places.caret.0, HIDDEN);
    assert!(places.mark.iter().all(|mark| mark.1 == HIDDEN));
}

#[test]
fn typed_text_has_no_half_characters() {
    let units = [0x61, 0xd83e, 0x62, 0xd83e, 0xdde1, 0xdde1];
    assert_eq!(characters(&units), "ab\u{1f9e1}");
}

#[test]
fn the_place_of_the_caret_waits_for_the_frame_of_the_last_edit() {
    let (mut phone, _, connection) = Phone::typing("one", true);
    phone.call(connection, wire::WATCH_PLACES, 2, 0);
    phone.refresh();
    phone.call(connection, wire::BATCH, 0, 0);
    phone.write(connection, wire::COMMIT, "x", 1);
    phone.refresh();
    phone.write(connection, wire::COMMIT, &"\nmore".repeat(20), 1);
    phone.call(connection, wire::BATCH_END, 0, 0);
    assert!(phone.asks(wire::SELECTION) && phone.asks(wire::FRAME));
    assert!(!phone.asks(wire::CARET), "the frame is of the edit before");
    assert!(phone.refresh() & wire::CARET != 0);
}

fn took(text: &str) -> (bool, Vec<Clip>) {
    (true, vec![Clip::Took(String::from(text))])
}

#[test]
fn the_panel_of_the_keyboard_copies_cuts_and_pastes() {
    let (mut phone, value, connection) = Phone::typing("one two", false);
    phone.call(connection, wire::SELECT, 0, 3);
    assert_eq!(
        phone.clip(connection, services::WANTS_COPY, ""),
        took("one")
    );
    assert_eq!(
        (value.get(), phone.told()),
        ("one two".into(), [0, 3, -1, -1])
    );
    assert_eq!(phone.clip(connection, services::WANTS_CUT, ""), took("one"));
    assert_eq!((value.get(), phone.told()), (" two".into(), [0, 0, -1, -1]));
    phone.write(connection, wire::COMMIT, "x", 1);
    let pasted = phone.clip(connection, services::WANTS_PASTE, "a\nb");
    assert_eq!(pasted, (true, vec![Clip::Read]));
    assert_eq!(
        (value.get(), phone.told()),
        ("xa b two".into(), [4, 4, -1, -1])
    );
    assert!(!phone.asks(wire::BEGIN));
    phone.key(54, 0x1000, Some('z'));
    assert_eq!(value.get(), "x two", "a paste is one step to undo");
}

#[test]
fn a_paste_meets_the_app_as_typed_text_does() {
    let [value] = values(["1"]);
    let bound = value.clone();
    let mut phone = Phone::new(move || {
        let digits = bound.clone();
        let filter = RenderEffect::new(move || {
            let text = digits.get();
            let kept: String = text.chars().filter(char::is_ascii_digit).collect();
            if kept != text {
                digits.set(kept);
            }
        });
        vec![
            field(&bound)
                .on_key(move |_| {
                    let _ = &filter;
                    Handled::No
                })
                .into_any(),
        ]
    });
    phone.tap_row(0);
    let connection = phone.connect();
    phone.clip(connection, services::WANTS_PASTE, "a2b3");
    assert_eq!(value.get(), "123");
    assert!(phone.asks(wire::BEGIN), "the app changed what was pasted");
    value.set("9".into());
    phone.clip(connection, services::WANTS_PASTE, "5");
    assert_eq!(value.get(), "95");
}

/// Presses every key that can copy, cut or paste, with all other keys held in
/// both ways that a keyboard says so, after `before`. Returns what happened to
/// the clipboard with each.
fn press_clipboard_keys(
    phone: &mut Phone,
    connection: i32,
    mut before: impl FnMut(&mut Phone),
) -> Vec<Clip> {
    const HELD: [(i32, i32); 4] = [(59, 1), (57, 2), (113, 0x1000), (117, 0x1_0000)];
    let letters = [
        (31, 'c'),
        (31, 'C'),
        (31, '\u{441}'),
        (52, 'x'),
        (52, 'X'),
        (50, 'v'),
    ];
    let keys = letters.map(|(code, letter)| (code, letter as i32));
    let mut clips = Vec::new();
    for (code, character) in keys.into_iter().chain([(277, 0), (278, 0), (279, 0)]) {
        for held in 0..16 {
            for by_state in [true, false] {
                before(phone);
                let held: Vec<_> = (0..4)
                    .filter(|key| held & 1 << key != 0)
                    .map(|key| HELD[key])
                    .collect();
                let state = held.iter().map(|key| key.1).sum::<i32>() * i32::from(by_state);
                let holds = if by_state { &[][..] } else { &held[..] };
                for key in holds {
                    phone.host.key(1, connection, 0, key.0, 0, 0);
                }
                phone.host.key(1, connection, 0, code, state, character);
                clips.extend(phone.follow("held"));
                for key in holds {
                    phone.host.key(1, connection, wire::KEY_UP, key.0, 0, 0);
                }
            }
        }
    }
    clips
}

#[test]
fn a_secret_takes_a_paste_and_gives_no_copy() {
    let texts = values(["", "", "", ""]);
    let fields = texts.clone();
    let masked = RwSignal::new(true);
    let masks = masked.clone();
    let mut phone = Phone::new(move || {
        let masks = masks.clone();
        vec![
            field(&fields[0]).password(move || masks.get()).into_any(),
            field(&fields[1]).sensitive(true).into_any(),
            field(&fields[2]).into_any(),
            field(&fields[3]).purpose(ImePurpose::Password).into_any(),
        ]
    });
    for (row, mask) in [(0, true), (0, false), (1, false), (2, false), (3, false)] {
        masked.set(mask);
        phone.refresh();
        phone.tap_row(row);
        let connection = phone.connect();
        let text = &texts[row as usize];
        let begin = |phone: &mut Phone| {
            text.set("secret".into());
            phone.call(connection, wire::SELECT_ALL, 0, 0);
        };
        begin(&mut phone);
        let clips = press_clipboard_keys(&mut phone, connection, |phone| {
            assert!(row == 2 || !text.get().is_empty(), "a key cut the text");
            begin(phone);
        });
        let copies = clips.iter().filter(|clip| **clip != Clip::Read).count();
        assert!(copies < clips.len(), "a key pastes");
        assert_eq!(copies > 0, row == 2, "field {row}, masked {mask}");
        if row == 2 {
            continue;
        }
        begin(&mut phone);
        for action in [services::WANTS_COPY, services::WANTS_CUT] {
            assert_eq!(phone.clip(connection, action, ""), (false, vec![]));
        }
        assert_eq!(text.get(), "secret");
        phone.clip(connection, services::WANTS_PASTE, "new");
        assert_eq!(text.get(), "new");
    }
}

#[test]
fn a_real_keyboard_copies_with_every_shortcut_of_the_desktop() {
    let (mut phone, value, _) = Phone::typing("", false);
    let clips = press_clipboard_keys(&mut phone, 0, |phone| {
        value.set("text".into());
        phone.key(29, 0x1000, Some('\u{444}'));
    });
    let took = |clip: &&Clip| **clip == Clip::Took(String::from("text"));
    assert!(!phone.key(i32::MIN, 0x1000, None) && !phone.key(300, 0x1000, None));
    let shortcuts = 2 * [0b0100, 0b0101, 0b1100, 0b1101, 0b1110, 0b1111].len();
    let always = 2 * 16;
    assert_eq!(
        clips.iter().filter(took).count(),
        5 * shortcuts + 2 * always
    );
    let reads = clips.iter().filter(|clip| **clip == Clip::Read).count();
    assert_eq!(reads, shortcuts + always);
}

#[test]
fn a_paste_needs_the_field_of_its_connection() {
    let texts = values(["", ""]);
    let fields = texts.clone();
    let mut phone = Phone::new(move || fields.iter().map(|text| field(text).into_any()).collect());
    phone.tap_row(0);
    let first = phone.connect();
    phone.tap_row(1);
    phone.host.key(1, 0, 0, 279, 0, 0);
    phone.tap_row(0);
    phone.follow("late");
    phone.tap_row(1);
    let second = phone.connect();
    for action in [services::WANTS_PASTE, services::WANTS_CUT] {
        assert_eq!(phone.clip(first, action, "lost"), (false, vec![]));
    }
    phone.host.clipboard(1, second, services::WANTS_PASTE, None);
    phone.tap_row(0);
    phone.follow("late");
    assert_eq!(texts.map(|text| text.get()), ["", ""]);
}

#[test]
fn a_connection_leaves_the_clipboard_alone_while_nothing_shows_the_app() {
    let (mut phone, value, connection) = Phone::typing("one", false);
    phone.call(connection, wire::SELECT_ALL, 0, 0);
    phone
        .host
        .clipboard(1, connection, services::WANTS_PASTE, None);
    phone.host.stopped(1);
    phone.follow("late");
    for action in [
        services::WANTS_COPY,
        services::WANTS_CUT,
        services::WANTS_PASTE,
    ] {
        assert_eq!(phone.clip(connection, action, "held"), (false, vec![]));
    }
    assert_eq!(press_clipboard_keys(&mut phone, connection, |_| ()), []);
    phone.call(connection, wire::SELECT_ALL, 0, 0);
    phone.write(connection, wire::COMMIT, "word", 1);
    assert_eq!(value.get(), "word", "a word ends while the app goes");
}

#[test]
fn a_paste_into_a_word_in_progress_loses_nothing() {
    let (mut phone, value, connection) = Phone::typing("", false);
    phone.call(connection, wire::BATCH, 0, 0);
    phone.write(connection, wire::COMPOSE, "wo", 1);
    phone.clip(connection, services::WANTS_PASTE, "X");
    phone.call(connection, wire::BATCH_END, 0, 0);
    assert_eq!((value.get(), phone.told()), ("woX".into(), [3, 3, 0, 2]));
    phone.write(connection, wire::COMMIT, "word", 1);
    assert_eq!(
        (value.get(), phone.told()),
        ("wordX".into(), [4, 4, -1, -1])
    );
}

#[test]
fn a_cut_removes_only_where_it_was_made() {
    let texts = values(["one", "one"]);
    let fields = texts.clone();
    let moves = RwSignal::new(false);
    let focus = moves.clone();
    let mut phone = Phone::new(move || {
        let (leave, go) = (focus.clone(), focus.clone());
        let first = field(&fields[0]).on_key(move |event| {
            if event.pressed && event.key == Key::Character("X".into()) {
                leave.set(true);
            }
            Handled::No
        });
        let second = field(&fields[1]).focus_when(move || go.get());
        vec![first.into_any(), second.into_any()]
    });
    let select = |phone: &mut Phone, row| {
        phone.tap_row(row);
        let connection = phone.connect();
        phone.call(connection, wire::SELECT, 0, 3);
        connection
    };
    for real in [false, true] {
        select(&mut phone, 1);
        let connection = select(&mut phone, 0);
        let connection = if real { 0 } else { connection };
        phone.host.key(1, connection, 0, 277, 0, 0);
        select(&mut phone, 1);
        assert_eq!(phone.follow(""), took("one").1);
        assert_eq!(texts.clone().map(|text| text.get()), ["one", "one"]);
    }

    let connection = select(&mut phone, 0);
    phone.host.key(1, connection, 0, 52, 0x1001, 'X' as i32);
    assert!(moves.get() && phone.asks(wire::BEGIN), "the focus moved");
    let connection = phone.connect();
    phone.call(connection, wire::SELECT, 0, 3);
    assert_eq!(phone.follow(""), took("one").1);
    assert_eq!(texts.map(|text| text.get()), ["one", "one"]);
}

#[test]
fn a_cut_removes_nothing_once_the_selection_changed() {
    let (mut phone, value, connection) = Phone::typing("one one", false);
    phone.call(connection, wire::SELECT, 0, 3);
    phone.host.key(1, 0, 0, 277, 0, 0);
    phone.call(connection, wire::SELECT, 4, 7);
    assert_eq!(phone.follow(""), took("one").1);
    assert_eq!(value.get(), "one one");
    phone.host.key(1, 0, 0, 277, 0, 0);
    assert_eq!(phone.follow(""), took("one").1);
    assert_eq!(value.get(), "one ");
}
