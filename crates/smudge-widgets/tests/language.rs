//! A change of the person's language, seen through a whole app.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::editor::EditorEdit;
use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, WritingDirection, px};
use smudge_core::window::{self, Locale};
use smudge_test::Harness;
use smudge_text::{TextSystem, label, text_input};
use smudge_widgets::{Column, ScrollExt, button, column, modal, row, slider, table, virtual_list};

const LIST: Point = Point { x: 200.0, y: 200.0 };

fn reads(languages: &[&str]) -> Locale {
    let mut locale = Locale::default();
    locale.languages = languages.iter().map(|&tag| tag.into()).collect();
    locale
}

/// What a person can lose when an app is built again.
struct App {
    harness: Harness,
    note: RwSignal<String>,
    name: RwSignal<String>,
    offset: RwSignal<f32>,
    open: RwSignal<bool>,
    /// How often the title was put into words.
    titles: Rc<Cell<u32>>,
}

/// An app with a field, a list and a dialog that holds a field of its own.
fn app(person: &[&str]) -> App {
    TextSystem::bundled_only().install();
    let (note, name) = (
        RwSignal::new(String::from("draft")),
        RwSignal::new(String::new()),
    );
    let (offset, open) = (RwSignal::new(0.0), RwSignal::new(false));
    let titles = Rc::new(Cell::new(0));
    let page = (
        note.clone(),
        name.clone(),
        offset.clone(),
        open.clone(),
        Rc::clone(&titles),
    );
    let locale = reads(person);
    let mut harness = Harness::prepared(
        400.0,
        300.0,
        1.0,
        move |app| {
            app.set_languages(["en", "ar"]);
            app.set_system_locale(locale);
        },
        move || {
            let (note, name, offset, open, titles) = page;
            column()
                .child(label(move || {
                    titles.set(titles.get() + 1);
                    window::language().unwrap_or_default()
                }))
                .child(row().child(text_input(note).width(px(120.0))).child({
                    let open = open.clone();
                    button("Open").on_press(move || open.set(true))
                }))
                .child(
                    virtual_list(|| 500, 20.0, |index| label(format!("Row {index}")))
                        .offset(offset)
                        .height(px(160.0)),
                )
                .child(modal(open, move || {
                    column()
                        .width(px(200.0))
                        .height(px(80.0))
                        .accessible_label("Rename")
                        .child(text_input(name.clone()).width(px(90.0)))
                }))
        },
    );
    harness.settle();
    App {
        harness,
        note,
        name,
        offset,
        open,
        titles,
    }
}

impl App {
    /// Scrolls the list, opens the dialog and selects the end of a name.
    fn work(&mut self) {
        let harness = &mut self.harness;
        harness.move_to(LIST);
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: 130.0 },
        });
        harness.settle();
        self.open.set(true);
        harness.settle();
        if focused(harness).is_none_or(|node| node.role != Role::TextInput) {
            harness.press_key(Key::Tab);
        }
        harness.type_text("hello");
        harness.press_key(Key::Home);
        for _ in 0..2 {
            harness.press_key_with(
                Key::ArrowRight,
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
            );
        }
        harness.settle();
    }
}

fn focused(harness: &mut Harness) -> Option<SemanticsNode> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.focused)
}

#[test]
fn a_change_of_language_mirrors_a_running_app_and_keeps_its_state() {
    let mut app = app(&["en-US", "ar-EG"]);
    app.work();
    let before = focused(&mut app.harness).expect("the field of the dialog has the focus");
    let selected = before
        .text_selection
        .expect("the field reports its selection");
    assert_ne!(selected.anchor, selected.focus);
    assert_eq!((app.offset.get(), app.titles.get()), (130.0, 1));

    app.harness
        .app()
        .set_system_locale(reads(&["ar-EG", "en-US"]));
    app.harness.settle();

    let after = focused(&mut app.harness).expect("the field keeps the focus");
    assert_eq!(after.id, before.id);
    assert_eq!(after.text_selection, before.text_selection);
    assert_eq!(after.bounds.x0, 400.0 - before.bounds.x1);
    assert_eq!((app.offset.get(), app.titles.get()), (130.0, 2));
    assert!(app.open.get());

    app.harness.type_text("J");
    app.harness.settle();
    assert_eq!(app.name.get(), "Jllo");
    assert_eq!(app.note.get(), "draft");
    app.harness.assert_matches_full_repaint();
}

#[test]
fn a_changed_app_looks_like_one_that_started_in_the_language() {
    let mut changed = app(&["en"]);
    changed.harness.app().set_system_locale(reads(&["ar"]));
    changed.harness.settle();
    let mut started = app(&["ar"]);
    changed.harness.assert_matches(&started.harness);

    started.harness.app().set_system_locale(reads(&["en"]));
    started.harness.settle();
    started.harness.assert_matches(&app(&["en"]).harness);
}

#[test]
fn only_a_language_the_app_has_mirrors_it() {
    use WritingDirection::{LeftToRight, RightToLeft};

    let seen = RwSignal::new((None, LeftToRight));
    let shown = seen.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        label(move || {
            shown.set((window::language(), window::writing_direction()));
            window::locale().languages.join(" ")
        })
    });
    let mut now = |change: &dyn Fn(&mut smudge_core::app::App)| {
        change(harness.app());
        harness.settle();
        seen.get()
    };
    let tag = |tag: &str| Some(String::from(tag));

    assert_eq!(
        now(&|app| app.set_system_locale(reads(&["ar", "en"]))),
        (None, LeftToRight)
    );
    assert_eq!(
        now(&|app| app.set_languages(["en", "fr"])),
        (tag("en"), LeftToRight)
    );
    assert_eq!(
        now(&|app| app.set_languages(["en", "ar"])),
        (tag("ar"), RightToLeft)
    );
    assert_eq!(
        now(&|app| app.set_system_locale(reads(&["fr"]))),
        (tag("en"), LeftToRight)
    );
    assert_eq!(
        now(&|app| app.set_writing_direction(LeftToRight)),
        (tag("en"), LeftToRight)
    );
    assert_eq!(
        now(&|app| app.set_system_locale(reads(&["ar"]))),
        (tag("ar"), LeftToRight)
    );
    assert_eq!(
        now(&|app| app.set_writing_direction(RightToLeft)),
        (tag("ar"), RightToLeft)
    );
    assert_eq!(
        now(&|app| app.set_system_locale(reads(&["en"]))),
        (tag("en"), RightToLeft)
    );
}

/// A slider over a field with "hello world", both at the start of a window of
/// 400 by 200 and half as wide, in an app that has Arabic.
fn controls() -> (Harness, RwSignal<f64>, RwSignal<String>) {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(0.0);
    let text = RwSignal::new(String::from("hello world"));
    let (slid, typed) = (value.clone(), text.clone());
    let mut harness = Harness::prepared(
        400.0,
        200.0,
        1.0,
        |app| app.set_languages(["en", "ar"]),
        move || {
            column()
                .child(slider(slid, 0.0..=100.0, 1.0).width(px(200.0)))
                .child(text_input(typed).width(px(200.0)))
        },
    );
    harness.settle();
    (harness, value, text)
}

fn speak_arabic(harness: &mut Harness) {
    harness.app().set_system_locale(reads(&["ar"]));
    harness.settle();
}

fn middle_of(harness: &mut Harness, role: Role) -> Point {
    let nodes = harness.app().semantics_nodes();
    let node = nodes.iter().find(|node| node.role == role);
    let bounds = node.expect("the control shows").bounds;
    Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    }
}

#[test]
fn a_slider_held_during_the_change_goes_on_and_lets_go() {
    for finger in [false, true] {
        let (mut harness, value, _) = controls();
        let press = middle_of(&mut harness, Role::Slider);
        let at = |x| Point { x, y: press.y };
        if finger {
            harness.touch_down(1, at(20.0));
            harness.touch_move(1, press);
        } else {
            harness.button_down(at(20.0));
            harness.move_to(press);
        }
        harness.settle();
        assert_eq!(value.get(), 50.0);

        speak_arabic(&mut harness);
        assert_eq!(value.get(), 50.0, "nobody moved it");
        if finger {
            harness.touch_move(1, at(399.0));
            assert_eq!(value.get(), 0.0);
            harness.touch_move(1, at(300.0));
            harness.touch_up(1, at(300.0));
        } else {
            harness.move_to(at(399.0));
            assert_eq!(value.get(), 0.0);
            harness.move_to(at(300.0));
            harness.button_up(at(300.0));
        }
        harness.move_to(at(399.0));
        harness.settle();
        assert_eq!(value.get(), 50.0, "it was let go");
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_selection_drawn_during_the_change_goes_on_and_lets_go() {
    let (mut harness, _, text) = controls();
    let y = middle_of(&mut harness, Role::TextInput).y;
    harness.button_down(Point { x: 1.0, y });
    harness.move_to(Point { x: 50.0, y });
    harness.settle();
    let selection = |harness: &mut Harness| {
        let field = focused(harness).expect("the press gave the field the focus");
        field.text_selection.expect("the field tells its selection")
    };
    let before = selection(&mut harness);
    assert_ne!(before.anchor, before.focus);

    speak_arabic(&mut harness);
    assert_eq!(selection(&mut harness), before);
    harness.move_to(Point { x: 399.0, y });
    harness.button_up(Point { x: 399.0, y });
    harness.move_to(Point { x: 201.0, y });
    harness.settle();
    assert_eq!(selection(&mut harness).anchor, before.anchor);
    harness.type_text("!");
    assert_eq!(text.get(), "!", "the drag ended behind the last letter");
}

#[test]
fn a_list_held_during_the_change_stays_with_the_finger() {
    let mut app = app(&["en", "ar"]);
    let at = |y| Point { x: 200.0, y };
    app.harness.touch_down(1, at(200.0));
    app.harness.touch_move(1, at(150.0));
    app.harness.settle();
    let before = app.offset.get();
    assert!(before > 0.0);

    speak_arabic(&mut app.harness);
    assert_eq!(app.offset.get(), before);
    app.harness.touch_move(1, at(130.0));
    app.harness.settle();
    assert_eq!(app.offset.get(), before + 20.0);
    app.harness.touch_up(1, at(130.0));
    app.harness.settle();
    app.harness.assert_matches_full_repaint();
}

#[test]
fn a_word_composed_during_the_change_is_written_once() {
    let (mut harness, _, text) = controls();
    harness.press_key(Key::Tab);
    harness.press_key(Key::Tab);
    harness.press_key(Key::End);
    let compose = |harness: &mut Harness, text: &str| {
        harness.event(InputEvent::ImePreedit {
            text: text.into(),
            cursor: Some((text.len(), text.len())),
        });
        harness.settle();
    };
    compose(&mut harness, " ag");
    speak_arabic(&mut harness);
    let node = focused(&mut harness).expect("the field has the focus");
    let shown: String = node.text_runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(shown, "hello world ag");
    compose(&mut harness, " again");
    compose(&mut harness, "");
    harness.event(InputEvent::ImeCommit {
        text: " again".into(),
    });
    harness.settle();
    assert_eq!(text.get(), "hello world again");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_keyboard_edits_on_with_the_key_from_before_the_change() {
    let (mut harness, _, text) = controls();
    harness.press_key(Key::Tab);
    harness.press_key(Key::Tab);
    let surface = harness.app().root_surface();
    let edit = |harness: &mut Harness, key, word: &str, old: std::ops::Range<usize>| {
        let mut edit = EditorEdit::default();
        let end = old.start + word.len();
        edit.composing = Some(old.start..end);
        edit.selection = (end, end);
        edit.replace = vec![(old, word.into())];
        harness.event(InputEvent::ImeEdit { key, edit });
    };
    let key = harness
        .app()
        .editor_key(surface)
        .expect("a field has the focus");
    edit(&mut harness, key, "help", 0..5);
    harness.settle();

    let key = harness
        .app()
        .editor_key(surface)
        .expect("a field has the focus");
    harness.app().set_system_locale(reads(&["ar"]));
    edit(&mut harness, key, "helpful", 0..4);
    harness.settle();
    assert_eq!(text.get(), "helpful world");
    let key = harness
        .app()
        .editor_key(surface)
        .expect("a field has the focus");
    edit(&mut harness, key, "helper", 0..7);
    harness.settle();
    assert_eq!(text.get(), "helper world");
    assert_eq!(harness.app().refused_editor_edits(), 0);
}

#[test]
fn a_dragged_column_goes_on_from_its_width_after_the_change() {
    let widths = Rc::new(RefCell::new(None));
    let given = Rc::clone(&widths);
    let mut harness = Harness::prepared(
        400.0,
        200.0,
        1.0,
        |app| {
            app.set_languages(["en", "ar"]);
            app.set_system_locale(reads(&["en"]));
        },
        move || {
            let columns = [
                Column::new("Name", 180.0, 40.0, Align::Start, false),
                Column::new("Size", 80.0, 40.0, Align::End, false),
            ];
            let table = table(
                columns,
                || Rc::from([1_u64, 2]),
                |row| *row,
                |row, _| label(row.to_string()),
            );
            given.replace(Some(table.widths()));
            table.width(px(400.0)).height(px(200.0))
        },
    );
    harness.settle();
    let widths = widths.take().expect("the table is built");
    let at = |x| Point { x, y: 10.0 };
    harness.button_down(at(178.0));
    harness.move_to(at(228.0));
    harness.settle();
    assert_eq!(widths.get()[0], 230.0);
    harness.app().set_system_locale(reads(&["ar"]));
    harness.settle();
    harness.move_to(at(229.0));
    harness.settle();
    assert_eq!(widths.get()[0], 229.0);
    harness.move_to(at(209.0));
    harness.settle();
    assert_eq!(widths.get()[0], 249.0);
}
