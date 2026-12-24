//! Tests for the text that an input method of the host writes.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use proptest::prelude::*;
use smudge_core::element::{AnyElement, IntoElement, Placement};
use smudge_core::geometry::{Rect, Size};
use smudge_core::input::{ImePurpose, InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::{
    self, Capability, PopupPlace, SurfaceId, SurfaceRole, WindowAttributes, WindowHandle,
};
use smudge_test::TestEditor;
use smudge_text::{PressHold, TextAreaExt, TextInputExt, TextSystem, text_area, text_input};

use super::super::{Embedded, HostRequest, PixelFormat, PixelTarget, Presentation};
use super::{HostTextInput, InputMethodEdit};

const SIZE: Size = Size {
    width: 240.0,
    height: 80.0,
};

const ALL: [Capability; 3] = [
    Capability::SeveralWindows,
    Capability::Popup,
    Capability::InputMethod,
];

/// A host with a window of one or more fields, of which the first has the
/// focus.
struct Desk {
    app: Embedded,
    window: SurfaceId,
}

impl Desk {
    fn new<E: IntoElement + 'static>(build: impl FnOnce() -> E + 'static) -> Desk {
        Desk::that_can(ALL, build)
    }

    fn that_can<E: IntoElement + 'static>(
        can: impl IntoIterator<Item = Capability>,
        build: impl FnOnce() -> E + 'static,
    ) -> Desk {
        TextSystem::bundled_only().install();
        let mut app = Embedded::new(Instant::now, can, WindowAttributes::new(), build);
        let window = app.surfaces().next().expect("the app has a surface");
        app.configure(window, SIZE, 1.0);
        app.set_focus(Some(window));
        let mut desk = Desk { app, window };
        desk.draw(window);
        desk.app.take_requests();
        desk.key(Key::Tab);
        desk
    }

    /// Shows one field for `value` and returns what the host hears of it.
    fn field(value: &RwSignal<String>) -> (Desk, HostTextInput) {
        let value = value.clone();
        let mut desk = Desk::new(move || text_input(value));
        let field = desk.heard().pop().flatten().expect("the field is told");
        (desk, field)
    }

    /// Draws a whole frame of a surface and returns it.
    fn draw(&mut self, surface: SurfaceId) -> Vec<u8> {
        let (width, height) = self.app.pixel_size(surface).expect("the surface shows");
        let mut pixels = vec![0; (width * height * 4) as usize];
        let mut target = PixelTarget {
            pixels: &mut pixels,
            width,
            height,
            stride: width * 4,
            format: PixelFormat::Xrgb8888,
            age: 0,
        };
        let frame = self.app.render_cpu(surface, &mut target);
        let token = frame.expect("the target fits").token;
        self.app.presented(token, Presentation::Shown);
        pixels
    }

    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            let event = KeyEvent {
                key: key.clone(),
                pressed,
                repeat: false,
                modifiers,
                text: None,
            };
            self.app.handle_event(self.window, InputEvent::Key(event));
        }
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::default());
    }

    fn undo(&mut self) {
        let modifiers = Modifiers {
            control: cfg!(not(target_os = "macos")),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        };
        self.key_with(Key::Character("z".to_owned()), modifiers);
        self.app.advance();
    }

    /// Takes what the host hears of the fields.
    fn told(&mut self) -> Vec<(SurfaceId, Option<HostTextInput>)> {
        let requests = self.app.take_requests().into_iter();
        let told = requests.filter_map(|request| match request {
            HostRequest::TextInput(surface, field) => Some((surface, field)),
            _ => None,
        });
        told.collect()
    }

    fn heard(&mut self) -> Vec<Option<HostTextInput>> {
        self.told().into_iter().map(|(_, field)| field).collect()
    }

    /// Selects from the byte `anchor` to the byte `cursor` of the focused
    /// field, as something other than the input method does.
    fn select(&mut self, anchor: usize, cursor: usize) -> HostTextInput {
        {
            let mut lent = self.app.driver.app.surface_mut(self.window);
            let app = lent.as_mut().expect("the window is open");
            let key = app.editor_key(self.window).expect("a field has the focus");
            let field = app.focused_editor(key).expect("the key is new");
            let mut edit = field.span().edit();
            edit.selection = (anchor, cursor);
            app.handle_event(InputEvent::ImeEdit { key, edit });
        }
        self.app.advance();
        self.heard().pop().flatten().expect("the selection is told")
    }
}

fn commit(text: &str) -> InputMethodEdit {
    InputMethodEdit {
        commit: text.to_owned(),
        ..InputMethodEdit::default()
    }
}

fn preedit(text: &str) -> InputMethodEdit {
    InputMethodEdit {
        preedit: text.to_owned(),
        preedit_cursor: Some((text.len(), text.len())),
        ..InputMethodEdit::default()
    }
}

/// The text a host was told, with the anchor and the cursor in it.
fn text(field: &HostTextInput) -> (&str, usize, usize) {
    let text = field.text.as_ref().expect("the field tells its text");
    (text.text(), text.anchor(), text.cursor())
}

fn value(text: &str) -> RwSignal<String> {
    RwSignal::new(text.to_owned())
}

#[test]
fn the_host_hears_which_field_takes_text_and_when_none_does() {
    let mut desk = Desk::new(|| {
        panel()
            .column()
            .child(text_input(value("one")).purpose(ImePurpose::Email))
            .child(text_area(value("two\nlines")))
    });
    let heard = desk.heard();
    let [Some(first)] = &heard[..] else {
        panic!("the first field is told once: {heard:?}");
    };
    assert_eq!(first.purpose, ImePurpose::Email);
    assert!(!first.multiline && !first.sensitive && !first.by_input_method);
    assert_eq!(text(first).0, "one");

    desk.key(Key::Tab);
    let heard = desk.heard();
    let [None, Some(second)] = &heard[..] else {
        panic!("the first field ends before the second starts: {heard:?}");
    };
    assert!(second.multiline);
    assert_eq!(text(second).0, "two\nlines");
    assert!(second.area.y0 > first.area.y1);

    desk.app.set_focus(None);
    assert_eq!(desk.heard(), [None]);
    desk.app.set_focus(Some(desk.window));
    assert_eq!(desk.heard().len(), 1);
    desk.app.advance();
    desk.draw(desk.window);
    assert_eq!(desk.heard(), [], "nothing changed");
}

#[test]
fn a_field_of_another_surface_starts_after_the_one_before_ended() {
    let (mut desk, _) = Desk::field(&value("here"));
    let opened = desk
        .app
        .open_surface(WindowAttributes::new(), || ((), text_input(value("there"))));
    let (other, ()) = opened.expect("the host shows several surfaces");
    let first = std::mem::replace(&mut desk.window, other.id());
    desk.app.configure(other.id(), SIZE, 1.0);
    desk.draw(other.id());
    desk.key(Key::Tab);
    assert_eq!(desk.told(), [], "the surface has no focus yet");

    desk.app.set_focus(Some(other.id()));
    let told = desk.told();
    let [(ended, None), (started, Some(field))] = &told[..] else {
        panic!("one ends and one starts: {told:?}");
    };
    assert_eq!((*ended, *started), (first, other.id()));
    assert_eq!(text(field).0, "there");

    desk.app.close_surface(other.id());
    assert_eq!(desk.told(), [(other.id(), None)]);
}

#[test]
fn a_surface_that_the_app_closes_ends_its_field_first() {
    let mut desk = Desk::new(|| text_input(value("gone")));
    desk.heard();
    desk.app.with_app(|_| window::close());
    let requests = desk.app.take_requests();
    assert!(matches!(
        requests[..],
        [
            HostRequest::TextInput(_, None),
            HostRequest::CloseSurface(_)
        ]
    ));
}

#[test]
fn a_secret_says_that_it_is_one_and_keeps_its_text() {
    let secrets: [(ImePurpose, fn() -> AnyElement); 4] = [
        (ImePurpose::Password, || {
            text_input(value("word")).password(true).into_any()
        }),
        (ImePurpose::Password, || {
            let field = text_input(value("shown"));
            field.purpose(ImePurpose::Password).into_any()
        }),
        (ImePurpose::Normal, || {
            text_input(value("card")).sensitive(true).into_any()
        }),
        (ImePurpose::Normal, || {
            text_area(value("notes")).sensitive(true).into_any()
        }),
    ];
    for (purpose, build) in secrets {
        let mut desk = Desk::new(build);
        let field = desk.heard().pop().flatten().expect("the field is told");
        assert_eq!(field.purpose, purpose);
        assert!(field.sensitive);
        assert_eq!(field.text, None);
    }
}

#[test]
fn a_host_without_an_input_method_hears_of_no_field() {
    let supported = Rc::new(RefCell::new(Vec::new()));
    for can in [&ALL[..2], &ALL[..]] {
        let told = Rc::clone(&supported);
        let mut desk = Desk::that_can(can.iter().copied(), move || {
            let can = window::supports(Capability::InputMethod);
            told.borrow_mut().push(can);
            text_input(value("alone"))
        });
        assert_eq!(desk.heard().len(), can.len() - 2);
    }
    assert_eq!(*supported.borrow(), [false, true]);
}

#[test]
fn the_caret_is_in_logical_pixels_on_every_scale() {
    let at = |scale: f32, desk: &mut Desk, surface: SurfaceId| {
        desk.window = surface;
        desk.app.configure(surface, SIZE, scale);
        desk.app.set_focus(Some(surface));
        desk.draw(surface);
        desk.key(Key::Tab);
        let field = desk.heard().pop().flatten().expect("the field is told");
        field.area
    };
    let build = || text_input(value("caret")).width(px(120.0));
    let mut desk = Desk::new(build);
    let place = SurfaceRole::Popup(PopupPlace::new(Rect::new(0.0, 0.0, 10.0, 10.0)));
    let mut opened = [WindowAttributes::new(), WindowAttributes::new().role(place)]
        .map(|attributes| -> WindowHandle {
            let opened = desk.app.open_surface(attributes, move || ((), build()));
            opened.expect("the host shows both").0
        })
        .into_iter();
    let mut next = || opened.next().expect("two are open").id();
    let first = desk
        .heard()
        .pop()
        .flatten()
        .expect("the field is told")
        .area;
    let output = at(2.0, &mut desk, next());
    let popup = at(1.5, &mut desk, next());
    for area in [output, popup] {
        for (one, other) in [
            (area.x0, first.x0),
            (area.y0, first.y0),
            (area.x1, first.x1),
            (area.y1, first.y1),
        ] {
            assert!((one - other).abs() <= 1.0, "{area:?} is not {first:?}");
        }
    }
}

#[test]
fn a_frame_that_moves_the_caret_tells_its_new_place() {
    let above = RwSignal::new(0.0);
    let height = above.clone();
    let mut desk = Desk::new(move || {
        panel()
            .column()
            .child(panel().height(move || px(height.get())))
            .child(text_input(value("moves")))
    });
    let before = desk.heard().pop().flatten().expect("the field is told");
    above.set(20.0);
    desk.app.advance();
    desk.draw(desk.window);
    let after = desk.heard().pop().flatten().expect("the caret moved");
    assert_eq!(after.area.y0, before.area.y0 + 20.0);
    assert_eq!(after.key, before.key);
}

#[test]
fn a_host_writes_into_a_field_in_a_menu() {
    let (open, written) = (RwSignal::new(false), value("a"));
    let (shown, text_of) = (open.clone(), written.clone());
    let mut desk = Desk::new(move || {
        let menu = move || {
            let row = panel().width(px(100.0)).height(px(90.0));
            let field = text_input(text_of.clone()).autofocus();
            panel().column().child(row).child(field)
        };
        let button = panel().width(px(60.0)).height(px(30.0));
        panel().child(button.overlay(shown, Placement::Below, menu))
    });
    open.set(true);
    desk.app.advance();
    desk.draw(desk.window);
    let menu = desk.app.surfaces().last().expect("the menu is a surface");
    let room = Size::new(1000.0, 1000.0);
    let (_, size) = desk.app.wanted_popup(menu, room).expect("it is a popup");
    desk.app.configure(menu, size, 1.0);
    desk.draw(menu);
    desk.app.set_focus(Some(menu));

    let told = desk.told();
    let Some((surface, Some(field))) = told.last() else {
        panic!("the field is told: {told:?}");
    };
    assert_eq!(*surface, menu);
    let area = field.area;
    assert!(area.y0 >= 90.0 && area.y1 < size.height + 1.0, "{area:?}");
    let key = desk.app.compose(field.key, commit(" word"));
    let key = key.expect("the field stays");
    desk.app.advance();
    assert_eq!(written.get(), "a word");
    assert!(desk.app.compose(key, preedit("go")).is_some());
}

#[test]
fn the_place_for_suggestions_follows_the_caret() {
    let text = "a name that is longer than the room beside a caret";
    let mut desk = Desk::new(move || text_input(value(text)).width(px(400.0)));
    let areas = [Key::Home, Key::End].map(|key| {
        desk.key(key);
        desk.draw(desk.window);
        let field = desk.heard().pop().flatten().expect("the caret moved");
        field.area
    });
    assert!(areas[0].x1 < areas[1].x0, "{areas:?}");
}

#[test]
fn what_arrives_together_is_one_change_and_one_step_to_undo() {
    let written = value("a にほ");
    let (mut desk, field) = Desk::field(&written);
    let field = desk
        .app
        .compose(field.key, preedit("x"))
        .expect("the field stays");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (log, watched) = (Rc::clone(&seen), written.clone());
    let _watch = RenderEffect::new(move || log.borrow_mut().push(watched.get()));

    let mut edit = commit("日本");
    edit.delete_before = "にほ".len();
    edit.preedit = "go".to_owned();
    edit.preedit_cursor = Some((2, 2));
    assert!(desk.app.compose(field, edit).is_some());
    desk.app.advance();
    assert_eq!(*seen.borrow(), ["a にほ", "a 日本"]);
    let field = desk.heard().pop().flatten().expect("the text changed");
    assert_eq!(text(&field).0, "a 日本", "the composed text is not in it");
    assert!(field.by_input_method);

    assert!(desk.app.compose(field.key, preedit("")).is_some());
    desk.undo();
    assert_eq!(written.get(), "a にほ");
}

#[test]
fn a_commit_replaces_the_selection_with_what_is_deleted_around_it() {
    let written = value("one two three");
    let (mut desk, _) = Desk::field(&written);
    let field = desk.select(7, 4);
    let mut edit = commit("2");
    (edit.delete_before, edit.delete_after) = (1, 1);
    desk.app.compose(field.key, edit);
    desk.app.advance();
    assert_eq!(written.get(), "one2three");
    desk.undo();
    assert_eq!(written.get(), "one two three");

    let field = desk.select(7, 4);
    let mut edit = InputMethodEdit::default();
    (edit.delete_before, edit.delete_after) = (1, 1);
    desk.app.compose(field.key, edit);
    let field = desk.heard().pop().flatten().expect("the text changed");
    assert_eq!(text(&field), ("onetwothree", 6, 3), "the selection stays");
}

#[test]
fn text_that_is_composed_over_a_selection_is_one_step_to_undo() {
    let written = value("one two three");
    let (mut desk, _) = Desk::field(&written);
    let field = desk.select(4, 7);
    let mut edit = preedit("w");
    edit.delete_before = 1;
    let key = desk.app.compose(field.key, edit);
    desk.app.advance();
    assert_eq!(written.get(), "one three", "it is replaced as by typing");
    let key = key.expect("the field stays");
    desk.app.compose(key, preedit(""));
    desk.undo();
    assert_eq!(written.get(), "one two three");
}

#[test]
fn messages_in_one_turn_follow_each_other_by_their_keys() {
    let written = value("");
    let (mut desk, field) = Desk::field(&written);
    let mut key = field.key;
    for edit in [preedit("k"), preedit("か"), commit("か"), commit("な")] {
        key = desk.app.compose(key, edit).expect("the field stays");
    }
    let mut edit = commit("カナ");
    edit.delete_before = "かな".len();
    desk.app.compose(key, edit).expect("the field stays");
    desk.app.advance();
    assert_eq!(written.get(), "カナ");
    assert_eq!(desk.heard().len(), 1, "only the newest state waits");
}

#[test]
fn a_change_of_the_app_leaves_a_late_deletion_out_and_keeps_the_word() {
    let written = value("draft");
    let (mut desk, field) = Desk::field(&written);
    written.set("sent".to_owned());
    let mut edit = commit("!");
    edit.delete_before = 2;
    desk.app.compose(field.key, edit).expect("the field stays");
    desk.app.advance();
    assert_eq!(written.get(), "sent!");
}

#[test]
fn a_deletion_that_does_not_fit_the_told_text_is_left_out() {
    for (before, after) in [(1, 0), (0, 1), (9, 0), (usize::MAX, usize::MAX)] {
        let written = value("é");
        let (mut desk, _) = Desk::field(&written);
        let field = desk.select(
            if before == 0 { 0 } else { 2 },
            if before == 0 { 0 } else { 2 },
        );
        let mut edit = commit("x");
        (edit.delete_before, edit.delete_after) = (before, after);
        desk.app.compose(field.key, edit);
        desk.app.advance();
        assert_eq!(written.get().replace('x', ""), "é");
        assert_eq!(written.get().len(), 3);
    }

    for purpose in [ImePurpose::Normal, ImePurpose::Password] {
        let written = value("secret");
        let shown = written.clone();
        let sensitive = purpose == ImePurpose::Normal;
        let field = move || text_input(shown).purpose(purpose).sensitive(sensitive);
        let mut desk = Desk::new(field);
        let field = desk.heard().pop().flatten().expect("the field is told");
        assert_eq!(field.text, None);
        let mut edit = commit("s");
        edit.delete_before = 3;
        desk.app.compose(field.key, edit);
        desk.app.advance();
        assert_eq!(written.get(), "secrets");
    }
}

#[test]
fn each_side_of_a_deletion_counts_in_the_told_text_alone() {
    let content = "a".repeat(4499) + "b" + "c" + &"d".repeat(1499);
    for (anchor, cursor, before, after, left) in [
        (0, 4500, 0, 1, 5999),
        (0, 4500, 1, 1, 5999),
        (6000, 1500, 1, 0, 5999),
        (6000, 1500, 1, 1, 5999),
        (100, 4500, 1, 0, 6000),
    ] {
        let written = value(&content);
        let shown = written.clone();
        let mut desk = Desk::new(move || text_area(shown));
        desk.heard();
        let field = desk.select(anchor, cursor);
        let mut edit = InputMethodEdit::default();
        (edit.delete_before, edit.delete_after) = (before, after);
        desk.app.compose(field.key, edit).expect("the field stays");
        desk.app.advance();
        assert_eq!(written.get().len(), left, "{anchor}..{cursor}");
    }
}

#[test]
fn an_app_that_rewrites_the_finished_text_gives_the_next_key() {
    let written = value("");
    let (mut desk, field) = Desk::field(&written);
    let shown = written.clone();
    let _loud = RenderEffect::new(move || {
        let text = shown.get();
        let loud = text.to_uppercase();
        if text != loud {
            shown.set(loud);
        }
    });
    desk.app.compose(field.key, commit("abc"));
    desk.app.advance();
    let field = desk.heard().pop().flatten().expect("the text changed");
    assert_eq!(text(&field), ("ABC", 3, 3));
    let mut edit = commit("d");
    edit.delete_before = 1;
    desk.app.compose(field.key, edit);
    desk.app.advance();
    assert_eq!(written.get(), "ABD");
}

#[test]
fn a_cursor_outside_of_the_composed_text_does_no_harm() {
    let written = value("");
    let (mut desk, field) = Desk::field(&written);
    let mut key = field.key;
    for cursor in [(1, 2), (9, 9), (3, 0), (usize::MAX, 0)] {
        let mut edit = preedit("日本");
        edit.preedit_cursor = Some(cursor);
        key = desk.app.compose(key, edit).expect("the field stays");
        desk.draw(desk.window);
    }
    desk.app.compose(key, commit("日本"));
    desk.app.advance();
    assert_eq!(written.get(), "日本");
}

#[test]
fn what_comes_for_a_field_that_lost_the_focus_changes_nothing() {
    let (one, two) = (value("one"), value("two"));
    let shown = [one.clone(), two.clone()];
    let mut desk = Desk::new(move || panel().column().children(shown.map(text_input)));
    let first = desk.heard().pop().flatten().expect("the field is told");
    desk.app.compose(first.key, preedit("x"));
    desk.key(Key::Tab);
    for edit in [commit("late"), preedit("late")] {
        assert_eq!(desk.app.compose(first.key, edit), None);
    }
    desk.app.set_focus(None);
    let second = desk.heard();
    assert_eq!(second.last(), Some(&None));

    desk.app.set_focus(Some(desk.window));
    let second = desk.heard().pop().flatten().expect("the field is told");
    desk.app.set_focus(None);
    assert_eq!(desk.app.compose(second.key, commit("late")), None);
    desk.app.set_focus(Some(desk.window));
    assert_eq!(desk.app.compose(second.key, commit("late")), None);
    let third = desk.heard().pop().flatten().expect("the field is told");
    desk.app.configure(desk.window, Size::new(0.0, 0.0), 1.0);
    assert_eq!(desk.app.compose(third.key, commit("late")), None);
    desk.app.configure(desk.window, SIZE, 1.0);
    assert_eq!(desk.app.compose(third.key, commit("late")), None);
    desk.app.advance();
    assert_eq!((one.get(), two.get()), ("one".to_owned(), "two".to_owned()));
}

#[test]
fn a_key_from_before_another_surface_had_the_focus_is_void() {
    let written = value("kept");
    let (mut desk, field) = Desk::field(&written);
    let opened = desk
        .app
        .open_surface(WindowAttributes::new(), || ((), text_input(value("other"))));
    let (other, ()) = opened.expect("the host shows several surfaces");
    desk.app.set_focus(Some(other.id()));
    desk.app.set_focus(Some(desk.window));
    assert_eq!(desk.app.compose(field.key, commit("late")), None);
    let field = desk.heard().pop().flatten().expect("the field is told");
    assert!(desk.app.compose(field.key, commit("!")).is_some());
    desk.app.advance();
    assert_eq!(written.get(), "kept!");
}

#[test]
fn a_field_that_loses_the_focus_drops_what_was_composed() {
    let written = value("kept");
    let (mut desk, field) = Desk::field(&written);
    let before = desk.draw(desk.window);
    desk.app.compose(field.key, preedit("gone"));
    assert!(desk.draw(desk.window) != before, "the composed text shows");
    desk.app.set_focus(None);
    desk.app.set_focus(Some(desk.window));
    assert!(desk.draw(desk.window) == before, "it is gone");
    let field = desk.heard().pop().flatten().expect("the field is told");
    desk.app.compose(field.key, commit("!"));
    desk.app.advance();
    assert_eq!(written.get(), "kept!");
}

#[test]
fn a_field_that_becomes_a_secret_tells_no_more_text() {
    let editor = TestEditor::new("open");
    let shown = editor.clone();
    let mut desk = Desk::new(move || shown.element());
    let field = desk.heard().pop().flatten().expect("the field is told");
    assert_eq!(text(&field).0, "open");

    editor.set_sensitive(true);
    editor.write("hidden");
    desk.app.advance();
    let field = desk.heard().pop().flatten().expect("the text changed");
    assert!(field.sensitive);
    assert_eq!(field.text, None);

    editor.set_sensitive(false);
    desk.app.advance();
    let field = desk.heard().pop().flatten().expect("it is no secret now");
    editor.set_sensitive(true);
    let mut edit = commit("!");
    edit.delete_before = 1;
    desk.app.compose(field.key, edit).expect("the field stays");
    assert_eq!(editor.text(), "hidden!");
}

#[test]
fn a_field_that_takes_several_lines_from_now_on_says_so() {
    let editor = TestEditor::new("one");
    let shown = editor.clone();
    let mut desk = Desk::new(move || shown.element());
    let before = desk.heard().pop().flatten().expect("the field is told");
    editor.set_multiline(true);
    desk.app.advance();
    let after = desk.heard().pop().flatten().expect("the lines are told");
    assert_eq!((before.multiline, after.multiline), (false, true));
}

#[test]
fn each_word_of_the_input_method_is_a_step_to_undo_by_itself() {
    let written = value("");
    let (mut desk, field) = Desk::field(&written);
    let mut key = field.key;
    for letter in ["a", "b", "c"] {
        key = desk
            .app
            .compose(key, commit(letter))
            .expect("the field stays");
    }
    for left in ["ab", "a", ""] {
        desk.undo();
        assert_eq!(written.get(), left);
    }
}

#[test]
fn a_field_that_a_press_holds_takes_nothing_and_says_so() {
    let written = value("12");
    let hold = PressHold::new();
    let (shown, held) = (written.clone(), hold.clone());
    let mut desk = Desk::new(move || text_input(shown).press_hold(held));
    let field = desk.heard().pop().flatten().expect("the field is told");
    hold.claim();
    let mut edit = commit("3");
    edit.preedit = "4".to_owned();
    assert_eq!(desk.app.compose(field.key, edit), None);
    hold.release();
    desk.app.advance();
    assert_eq!(written.get(), "12");
    assert!(desk.app.compose(field.key, commit("3")).is_some());
    assert_eq!(written.get(), "123");
}

#[test]
fn the_host_hears_whether_the_input_method_made_the_change() {
    let written = value("");
    let (mut desk, field) = Desk::field(&written);
    desk.app.compose(field.key, commit("a\nb"));
    let own = desk.heard().pop().flatten().expect("the text changed");
    assert_eq!(text(&own).0, "a b", "a field of one line keeps no break");
    assert!(own.by_input_method);

    written.set("else".to_owned());
    desk.app.advance();
    let other = desk.heard().pop().flatten().expect("the text changed");
    assert_eq!(text(&other).0, "else");
    assert!(!other.by_input_method);

    desk.key(Key::Home);
    let moved = desk.heard().pop().flatten().expect("the caret moved");
    assert_eq!(text(&moved).2, 0);
    assert!(!moved.by_input_method);

    desk.app.compose(moved.key, preedit("x"));
    let own = desk.heard().pop().flatten().expect("the text changed");
    assert!(own.by_input_method, "the host knew of the caret");
    desk.key(Key::End);
    desk.app.compose(own.key, commit("y"));
    let both = desk.heard().pop().flatten().expect("the text changed");
    assert!(!both.by_input_method, "the host missed the caret");
}

#[test]
fn what_the_app_writes_is_no_change_of_the_input_method() {
    let written = value("");
    let (mut desk, field) = Desk::field(&written);
    let shown = written.clone();
    let _loud = RenderEffect::new(move || {
        let text = shown.get();
        let loud = text.to_uppercase();
        if text != loud {
            shown.set(loud);
        }
    });
    for (word, composed, whole) in [("abc", "k", "ABC"), ("d", "", "ABCD")] {
        let mut edit = commit(word);
        edit.preedit = composed.to_owned();
        let key = desk.told().pop().and_then(|(_, field)| field);
        let key = key.map_or(field.key, |field| field.key);
        desk.app.compose(key, edit).expect("the field stays");
        desk.app.advance();
        let after = desk.heard().pop().flatten().expect("the text changed");
        assert_eq!(text(&after).0, whole);
        assert!(!after.by_input_method, "the app wrote {whole}");
    }

    let mut edit = desk.app.with_app(|app| {
        let key = app
            .editor_key(app.root_surface())
            .expect("it has the focus");
        app.focused_editor(key)
            .expect("the key is new")
            .span()
            .edit()
    });
    edit.selection = (0, 0);
    written.set("ELSE".to_owned());
    let key = field.key.editor;
    let late = InputEvent::ImeEdit { key, edit };
    desk.app.handle_event(desk.window, late);
    let after = desk.heard().pop().flatten().expect("the text changed");
    assert_eq!(text(&after), ("ELSE", 4, 4));
    assert!(!after.by_input_method, "the edit was refused");
}

#[test]
fn single_events_of_an_input_method_reach_the_field_too() {
    let written = value("");
    let (mut desk, field) = Desk::field(&written);
    let text = "か".to_owned();
    desk.app
        .handle_event(desk.window, InputEvent::ImeCommit { text });
    let after = desk.heard().pop().flatten().expect("the text changed");
    assert!(after.by_input_method);
    assert_eq!(written.get(), "か");

    let mut edit = desk.app.with_app(|app| {
        let field = app
            .focused_editor(after.key.editor)
            .expect("the key is new");
        field.span().edit()
    });
    edit.replace = vec![(0.."か".len(), "x".to_owned())];
    edit.selection = (1, 1);
    let old = InputEvent::ImeEdit {
        key: field.key.editor,
        edit: edit.clone(),
    };
    desk.app.handle_event(desk.window, old);
    assert_eq!(written.get(), "か", "the key is old");
    let key = after.key.editor;
    desk.app
        .handle_event(desk.window, InputEvent::ImeEdit { key, edit });
    desk.app.advance();
    assert_eq!(written.get(), "x");
}

#[test]
fn a_host_that_takes_nothing_gathers_no_pile() {
    let mut desk = Desk::new(|| {
        panel()
            .column()
            .child(text_input(value("one")))
            .child(text_input(value("two")))
    });
    for _ in 0..20 {
        desk.key(Key::Tab);
    }
    assert!(matches!(desk.heard()[..], [None, Some(_)]));
}

#[test]
fn a_host_that_never_answers_holds_nothing_up() {
    let written = value("");
    let (mut desk, _) = Desk::field(&written);
    for _ in 0..50 {
        let event = KeyEvent {
            key: Key::Character("a".to_owned()),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: Some("a".to_owned()),
        };
        desk.app.handle_event(desk.window, InputEvent::Key(event));
        desk.app.advance();
        desk.draw(desk.window);
    }
    assert_eq!(written.get().len(), 50);
    let heard = desk.heard();
    let [Some(field)] = &heard[..] else {
        panic!("only the newest state waits: {heard:?}");
    };
    assert_eq!(text(field).2, 50);
}

/// The state of a long field, which the test compares with what the host got.
fn check_cut(content: &str, anchor: usize, cursor: usize) {
    let shown = content.to_owned();
    let mut desk = Desk::new(move || text_area(RwSignal::new(shown)));
    desk.heard();
    desk.select(0, 0);
    let field = match (anchor, cursor) {
        (0, 0) => return,
        _ => desk.select(anchor, cursor),
    };
    let around = field.text.as_ref().expect("the field tells its text");
    let (start, end) = (around.start(), around.start() + around.text().len());
    assert!(around.text().len() <= 4000);
    assert_eq!(content.get(start..end), Some(around.text()));
    assert_eq!(start + around.cursor(), cursor);
    assert_eq!(start + around.anchor(), anchor.clamp(start, end));
    let long = anchor.abs_diff(cursor) > 4000;
    assert!(long || (start + around.anchor()) == anchor);
    let whole = content.len().min(4000).saturating_sub(8);
    assert!(around.text().len() >= if long { whole.min(1990) } else { whole });
}

#[test]
fn a_selection_longer_than_the_told_text_is_cut_at_the_far_end() {
    check_cut("a", 1, 1);
    let content = "日本語".repeat(1000);
    let long = 3 * 2000;
    for (anchor, cursor) in [(0, long), (long, 0), (1500, 9000), (9000, 1500)] {
        check_cut(&content, anchor, cursor);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn the_told_text_is_part_of_the_field_around_the_cursor(
        parts in prop::collection::vec("[aé日😀 \n]{0,900}", 1..6),
        ends in (any::<prop::sample::Index>(), any::<prop::sample::Index>()),
    ) {
        let content = parts.concat();
        let places: Vec<_> = content
            .char_indices()
            .map(|(at, _)| at)
            .chain([content.len()])
            .collect();
        check_cut(&content, *ends.0.get(&places), *ends.1.get(&places));
    }
}
