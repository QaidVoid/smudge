use smudge_core::app::App;
use smudge_core::element::{Element, IntoElement};
use smudge_core::geometry::Point;
use smudge_core::input::{ImePurpose, InputEvent, Key, Modifiers};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::restore::came_back;
use smudge_core::style::{WritingDirection, px};
use smudge_core::widget::panel;
use smudge_test::Harness;

use crate::{
    CaretRange, TextArea, TextAreaExt, TextDocument, TextInput, TextInputExt, TextSystem,
    text_area, text_area_document, text_input,
};

const LONG: &str = "one two three four five six seven\neight\nnine\nten\neleven\ntwelve";

/// Starts an app from what `ended` keeps, if there is one before it.
fn start<E: IntoElement>(
    ended: Option<&mut Harness>,
    direction: WritingDirection,
    build: impl FnOnce() -> E,
) -> Harness {
    TextSystem::bundled_only().install();
    let record = ended.and_then(save);
    let restore = |app: &mut App| {
        app.set_writing_direction(direction);
        if let Some(record) = record {
            app.restore_state(&record).expect("a whole record");
        }
    };
    let mut harness = Harness::prepared(160.0, 100.0, 1.0, restore, build);
    harness.settle();
    harness
}

fn save(harness: &mut Harness) -> Option<Vec<u8>> {
    harness.app().save_state(true, |line| panic!("{line}"))
}

fn input(value: &RwSignal<String>) -> Element<TextInput> {
    let input = text_input(value.clone()).restore_key("name");
    input.width(px(100.0)).autofocus()
}

fn sized(area: Element<TextArea>) -> Element<TextArea> {
    area.width(px(140.0)).height(px(60.0)).autofocus()
}

fn press(harness: &mut Harness, key: Key, count: usize, shift: bool) {
    for _ in 0..count {
        let modifiers = Modifiers {
            shift,
            ..Modifiers::default()
        };
        harness.press_key_with(key.clone(), modifiers);
    }
    harness.settle();
}

/// Scrolls the area away from its caret.
fn wheel(harness: &mut Harness) {
    let picture = |harness: &Harness| {
        let pixels = (0..140 * 60).map(|at| harness.pixel(at % 140, at / 140));
        pixels.collect::<Vec<_>>()
    };
    let before = picture(harness);
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -15.0 },
    });
    harness.settle();
    assert!(picture(harness) != before, "it did not scroll");
}

#[test]
fn a_field_comes_back_as_it_was_left() {
    use WritingDirection::{LeftToRight, RightToLeft};

    for direction in [LeftToRight, RightToLeft] {
        let mut ended = start(None, direction, || input(&RwSignal::new(String::new())));
        ended.type_text("a name far wider than its field");
        press(&mut ended, Key::Home, 1, false);
        press(&mut ended, Key::ArrowRight, 2, false);
        press(&mut ended, Key::ArrowLeft, 2, false);
        press(&mut ended, Key::End, 1, false);
        press(&mut ended, Key::ArrowLeft, 4, true);
        let value = RwSignal::new(String::from("from the disk"));
        let mut opened = start(Some(&mut ended), direction, || input(&value));
        assert_eq!(value.get(), "a name far wider than its field");
        opened.assert_matches(&ended);
        for harness in [&mut ended, &mut opened] {
            harness.type_text("!");
            harness.settle();
        }
        assert_eq!(value.get(), "a name far wider than its f!");
        opened.assert_matches(&ended);
    }
}

#[test]
fn an_area_comes_back_scrolled_away_from_its_caret() {
    use WritingDirection::{LeftToRight, RightToLeft};

    let string = || text_area(RwSignal::new(String::from(LONG)));
    let document = || text_area_document(RwSignal::new(TextDocument::from(LONG)));
    let areas: [&dyn Fn() -> Element<TextArea>; 2] = [&string, &document];
    for area in areas {
        for direction in [LeftToRight, RightToLeft] {
            let build = || sized(area().restore_key("note"));
            let mut ended = start(None, direction, build);
            press(&mut ended, Key::ArrowDown, 12, false);
            press(&mut ended, Key::ArrowUp, 1, false);
            wheel(&mut ended);
            let mut opened = start(Some(&mut ended), direction, build);
            opened.assert_matches(&ended);
            let mut again = start(Some(&mut opened), direction, build);
            again.assert_matches(&ended);
            again.type_text("x");
            ended.type_text("x");
            for harness in [&mut again, &mut ended] {
                harness.settle();
            }
            again.assert_matches(&ended);
        }
    }
}

#[test]
fn a_caret_comes_back_at_the_end_of_its_line() {
    let direction = WritingDirection::LeftToRight;
    let build = || sized(text_area(RwSignal::new(String::from(LONG))).restore_key("note"));
    let mut ended = start(None, direction, build);
    press(&mut ended, Key::ArrowUp, 12, false);
    press(&mut ended, Key::End, 1, false);
    let opened = start(Some(&mut ended), direction, build);
    opened.assert_matches(&ended);
}

#[test]
fn a_field_that_never_showed_keeps_what_it_got_back() {
    let direction = WritingDirection::LeftToRight;
    let build = || sized(text_area(RwSignal::new(String::from(LONG))).restore_key("note"));
    let mut ended = start(None, direction, build);
    wheel(&mut ended);
    let record = save(&mut ended).expect("a record");
    let restore = |app: &mut App| app.restore_state(&record).expect("a whole record");
    let mut unseen = Harness::prepared(160.0, 100.0, 1.0, restore, build);
    start(Some(&mut unseen), direction, build).assert_matches(&ended);
}

#[test]
fn the_selection_of_the_app_takes_over_what_came_back() {
    let direction = WritingDirection::LeftToRight;
    for key_first in [false, true] {
        let build = |selection: &RwSignal<CaretRange>| {
            let area = text_area(RwSignal::new(String::from(LONG)));
            sized(if key_first {
                area.restore_key("note").selection(selection.clone())
            } else {
                area.selection(selection.clone()).restore_key("note")
            })
        };
        let selection = RwSignal::new(CaretRange::new(11, 4));
        let mut ended = start(None, direction, || build(&selection));
        let selection = RwSignal::new(CaretRange::at(0));
        let opened = start(Some(&mut ended), direction, || build(&selection));
        assert_eq!(selection.get(), CaretRange::new(11, 4), "{key_first}");
        opened.assert_matches(&ended);
    }
}

#[test]
fn a_selection_that_the_app_sets_after_the_build_counts() {
    let direction = WritingDirection::LeftToRight;
    let build = |selection: &RwSignal<CaretRange>| {
        let area = text_area(RwSignal::new(String::from(LONG)));
        sized(area.selection(selection.clone()).restore_key("note"))
    };
    let selection = RwSignal::new(CaretRange::at(LONG.len()));
    let mut ended = start(None, direction, || build(&selection));
    let selection = RwSignal::new(CaretRange::at(0));
    let opened = start(Some(&mut ended), direction, || {
        let area = build(&selection);
        assert_eq!(selection.get().caret, LONG.len());
        selection.set(CaretRange::at(1));
        area
    });
    assert_eq!(selection.get(), CaretRange::at(1));
    let selection = RwSignal::new(CaretRange::at(1));
    opened.assert_matches(&start(None, direction, || build(&selection)));
}

#[test]
fn a_second_key_takes_the_place_of_the_first() {
    let direction = WritingDirection::LeftToRight;
    let text = |text: &str| RwSignal::new(String::from(text));
    let mut ended = start(None, direction, || {
        let fields = [("one", "first"), ("two", "second")];
        panel().children(fields.map(|(key, value)| text_input(text(value)).restore_key(key)))
    });
    let record = save(&mut ended).expect("a record");
    for (key, wanted) in [("two", "second"), ("none", "disk")] {
        let [name, note, other] = [text("disk"), text("disk"), text("disk")];
        let selection = RwSignal::new(CaretRange::at(2));
        let restore = |app: &mut App| app.restore_state(&record).expect("a whole record");
        let mut opened = Harness::prepared(160.0, 100.0, 1.0, restore, || {
            let field = text_input(name.clone()).restore_key("one");
            let field = field.restore_key(key);
            let first = text_input(other.clone()).restore_key("one");
            panel().child(field).child(first)
        });
        opened.settle();
        assert_eq!((name.get(), other.get()), (wanted.into(), "first".into()));
        assert!(save(&mut opened).is_some(), "each key has one field");
        let mut opened = Harness::prepared(160.0, 100.0, 1.0, restore, || {
            let area = text_area(note.clone()).selection(selection.clone());
            area.restore_key("one").restore_key(key)
        });
        opened.settle();
        assert_eq!(note.get(), wanted);
        let caret = if key == "two" { wanted.len() } else { 2 };
        assert_eq!(selection.get().caret, caret);
    }
}

#[test]
fn a_load_that_ends_after_the_build_can_leave_the_draft() {
    let direction = WritingDirection::LeftToRight;
    let mut ended = start(None, direction, || input(&RwSignal::new("disk".into())));
    ended.type_text(" and draft");
    let value = RwSignal::new(String::new());
    let load = RwSignal::new(false);
    let mut opened = start(Some(&mut ended), direction, || {
        let (loaded, value) = (load.clone(), value.clone());
        let field = input(&value);
        RenderEffect::new(move || {
            if loaded.get() && !came_back("name") {
                value.set(String::from("disk"));
            }
        });
        field
    });
    load.set(true);
    opened.settle();
    assert_eq!(value.get(), "disk and draft");
}

#[test]
fn a_secret_is_never_kept() {
    let direction = WritingDirection::LeftToRight;
    let secret = || RwSignal::new(String::from("hunter2"));
    let shown = RwSignal::new(false);
    let mut masked = start(None, direction, || {
        let shown = shown.clone();
        input(&secret()).password(move || !shown.get())
    });
    assert_eq!(save(&mut masked), None);
    shown.set(true);
    masked.settle();
    assert_eq!(save(&mut masked), None, "a password that is shown");
    let mut plain = start(None, direction, || {
        input(&secret()).purpose(ImePurpose::Password)
    });
    assert_eq!(save(&mut plain), None, "a password that is never masked");
    let mut open = start(None, direction, || {
        let field = input(&secret()).purpose(ImePurpose::Password);
        field.sensitive(false)
    });
    assert!(
        save(&mut open).is_some(),
        "the app says that it is no secret"
    );
    let mut card = start(None, direction, || input(&secret()).sensitive(true));
    assert_eq!(save(&mut card), None);
    let mut words = start(None, direction, || {
        sized(text_area(secret()).restore_key("words").sensitive(true))
    });
    assert_eq!(save(&mut words), None);
}

#[test]
fn what_an_input_method_composes_is_left_out() {
    let direction = WritingDirection::LeftToRight;
    let build = |text: &str| input(&RwSignal::new(String::from(text)));
    let mut ended = start(None, direction, || build("ab"));
    press(&mut ended, Key::ArrowLeft, 1, false);
    ended.event(InputEvent::ImePreedit {
        text: "xyz".into(),
        cursor: Some((3, 3)),
    });
    ended.settle();
    let opened = start(Some(&mut ended), direction, || build(""));
    let mut expected = start(None, direction, || build("ab"));
    press(&mut expected, Key::ArrowLeft, 1, false);
    opened.assert_matches(&expected);
}

#[test]
fn undo_goes_back_to_what_came_back_and_no_further() {
    let direction = WritingDirection::LeftToRight;
    let mut ended = start(None, direction, || {
        input(&RwSignal::new(String::from("draft")))
    });
    let value = RwSignal::new(String::from("from the disk"));
    let mut opened = start(Some(&mut ended), direction, || input(&value));
    opened.type_text("!");
    let undo = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    for _ in 0..3 {
        opened.press_key_with(Key::Character("z".into()), undo);
    }
    assert_eq!(value.get(), "draft");
}
