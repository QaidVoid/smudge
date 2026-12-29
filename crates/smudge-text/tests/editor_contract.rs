//! Behavior tests for the library's fields as an input method sees them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::animation::Spring;
use smudge_core::app::App;
use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::editor::{
    EditorChangeKind, EditorEdit, EditorKey, EditorOrigin, EditorPhase, EditorSpan, FocusedEditor,
    TextUnit,
};
use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{ClipboardAction, ImePurpose, InputEvent, Key, Modifiers};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::transform::{Affine, Transform};
use smudge_core::widget::panel;
use smudge_core::window::{SurfaceId, SurfaceRole, SurfaceState, ToplevelKind, WindowAttributes};
use smudge_test::Harness;
use smudge_text::{TextAreaExt, TextInputExt, TextSystem, text_area, text_input};

mod editor_model;

use editor_model::keyboard;

/// The phase, kind, origin, adjustment and text of one event.
type Seen = (
    EditorPhase,
    EditorChangeKind,
    EditorOrigin,
    bool,
    Option<String>,
);

/// A focused field with the text `text` and the caret at its end.
struct Field {
    harness: Harness,
    value: RwSignal<String>,
    seen: Rc<RefCell<Vec<Seen>>>,
}

impl Field {
    fn new(text: &str, build: impl FnOnce(RwSignal<String>) -> AnyElement) -> Field {
        TextSystem::bundled_only().install();
        let value = RwSignal::new(String::from(text));
        let bound = value.clone();
        let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
            panel().column().child(build(bound))
        });
        harness.frame();
        harness.click(Point { x: 5.0, y: 5.0 });
        let control = Modifiers {
            control: cfg!(not(target_os = "macos")),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        };
        harness.press_key_with(Key::End, control);
        harness.frame();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        harness.app().set_editor_observer(move |event| {
            log.borrow_mut().push((
                event.phase,
                event.kind,
                event.origin,
                event.adjusted,
                event.editor.text(0..event.editor.span().len()),
            ));
        });
        Field {
            harness,
            value,
            seen,
        }
    }

    fn input(text: &str) -> Field {
        Field::new(text, |value| text_input(value).height(px(20.0)).into_any())
    }

    fn key(&mut self) -> EditorKey {
        let app = self.harness.app();
        app.editor_key(app.root_surface())
            .expect("the field has the focus")
    }

    fn read<R>(&mut self, read: impl FnOnce(FocusedEditor<'_>) -> R) -> R {
        let key = self.key();
        let view = self.harness.app().focused_editor(key);
        read(view.expect("the current key names the field"))
    }

    fn span(&mut self) -> EditorSpan {
        self.read(|view| view.span())
    }

    /// Sends the edit `make` builds from the field as it is.
    fn send(&mut self, make: impl FnOnce(&FocusedEditor<'_>) -> EditorEdit) {
        let key = self.key();
        let edit = self.read(|view| make(&view));
        self.harness.event(InputEvent::ImeEdit { key, edit });
    }

    fn compose(&mut self, text: &str) {
        self.send(|view| keyboard::write(view, text, true));
    }

    fn commit(&mut self, text: &str) {
        self.send(|view| keyboard::write(view, text, false));
    }

    fn select(&mut self, anchor: usize, cursor: usize) {
        self.send(|view| {
            let mut edit = view.span().edit();
            edit.selection = (anchor, cursor);
            edit
        });
    }

    fn mark(&mut self, mark: Option<std::ops::Range<usize>>) {
        self.send(|view| {
            let mut edit = view.span().edit();
            edit.composing = mark;
            edit
        });
    }

    fn undo(&mut self) {
        let control = Modifiers {
            control: cfg!(not(target_os = "macos")),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        };
        self.harness
            .press_key_with(Key::Character("z".into()), control);
    }

    fn take_seen(&mut self) -> Vec<Seen> {
        self.seen.take()
    }
}

#[test]
fn composing_text_is_in_the_value_at_once_and_ends_in_one_undo_step() {
    let mut field = Field::input("aé日😀");
    field.select(1, 6);
    field.commit("x");
    assert_eq!(field.value.get(), "ax😀");
    field.undo();
    assert_eq!(field.value.get(), "aé日😀");

    field.select(1, 1);
    field.compose("k");
    field.compose("か");
    field.compose("かな");
    assert_eq!(field.value.get(), "aかなé日😀");
    assert_eq!(field.span().composing(), Some(1..7));
    field.commit("仮名");
    assert_eq!(field.value.get(), "a仮名é日😀");
    assert_eq!(field.span().composing(), None);
    field.undo();
    assert_eq!(field.value.get(), "aé日😀");
    assert_eq!(field.span().selection(), (1, 1));
}

#[test]
fn a_composition_replaced_by_nothing_leaves_no_undo_step() {
    let mut field = Field::input("");
    field.commit("ab");
    field.compose("か");
    field.compose("かな");
    field.compose("");
    assert_eq!(field.value.get(), "ab");
    assert_eq!(field.span().composing(), None);
    field.undo();
    assert_eq!(field.value.get(), "");
}

#[test]
fn the_edits_of_two_compositions_are_two_undo_steps() {
    let mut field = Field::input("");
    field.compose("on");
    field.compose("one");
    field.commit("one");
    field.commit(" ");
    field.compose("tw");
    field.compose("two");
    field.mark(None);
    field.mark(Some(0..3));
    field.compose("ONE");
    assert_eq!(field.value.get(), "ONE two");
    for text in ["one two", "one ", "one", ""] {
        field.undo();
        assert_eq!(field.value.get(), text);
    }
}

/// Applies `edit` through the surface `on` to the editor `key` names.
fn send_to(app: &mut App, on: SurfaceId, key: EditorKey, edit: EditorEdit) {
    let mut lent = app.surface_mut(on).expect("the surface is open");
    lent.handle_event(InputEvent::ImeEdit { key, edit });
}

#[test]
fn a_key_reaches_the_editor_of_its_own_surface_only() {
    let mut field = Field::input("one");
    let other = RwSignal::new(String::from("two"));
    let bound = other.clone();
    let app = field.harness.app();
    let first = app.root_surface();
    let small = WindowAttributes::new().size(Size::new(200.0, 100.0));
    let second = app
        .open_surface(small, move || panel().column().child(text_input(bound)))
        .id();
    let changes = Rc::new(RefCell::new(0));
    let count = Rc::clone(&changes);
    let mut lent = app.surface_mut(second).unwrap();
    lent.set_editor_observer(move |_| *count.borrow_mut() += 1);
    lent.frame();
    let node = lent.editor_key(first).expect("the root has a focus").node;
    assert!(lent.request_focus(node), "both trees use the same names");
    let mut keys = [first, second].map(|surface| lent.editor_key(surface).unwrap());
    while keys[0].revision != keys[1].revision {
        let behind = usize::from(keys[1].revision < keys[0].revision);
        let on = keys[behind].surface;
        let mut edit = lent.focused_editor(keys[behind]).unwrap().span().edit();
        let at = usize::from(edit.selection == (0, 0));
        edit.selection = (at, at);
        let key = keys[behind];
        lent.surface_mut(on)
            .unwrap()
            .handle_event(InputEvent::ImeEdit { key, edit });
        keys[behind] = lent.editor_key(on).unwrap();
    }
    drop(lent);
    let [one, two] = keys;
    assert_eq!(
        (one.node, one.focus, one.revision),
        (two.node, two.focus, two.revision)
    );
    assert_ne!(one, two);

    let read = |app: &App, key| app.focused_editor(key).unwrap().text(0..3).unwrap();
    assert_eq!(
        (read(app, one), read(app, two)),
        ("one".into(), "two".into())
    );
    let write = |app: &App, key| keyboard::write(&app.focused_editor(key).unwrap(), "x", false);
    let edit = write(app, two);
    let counted = *changes.borrow();
    send_to(app, first, two, edit.clone());
    let refused = |app: &mut App, on| app.surface_mut(on).unwrap().refused_editor_edits();
    assert_eq!((refused(app, first), refused(app, second)), (1, 0));
    assert_eq!(
        (app.editor_key(first), app.editor_key(second)),
        (Some(one), Some(two))
    );

    send_to(app, second, two, edit);
    assert_eq!(app.editor_key(first), Some(one), "the other key holds");
    assert_ne!(app.editor_key(second), Some(two));
    assert_eq!(*changes.borrow(), counted + 2);
    assert_eq!(field.value.get(), "one");
    assert!(other.get().contains('x') && other.get().len() == 4);

    let app = field.harness.app();
    let mut lent = app.surface_mut(second).unwrap();
    assert!(lent.editor_key(second).is_some());
    lent.set_surface_state(second, SurfaceState::Closed);
    assert_eq!(lent.editor_key(second), None, "closed while it is lent");
    drop(lent);
    assert_eq!(app.editor_key(second), None);
}

#[test]
fn a_surface_behind_a_modal_dialog_refuses_edits() {
    let mut field = Field::input("one");
    let before = field.key();
    let app = field.harness.app();
    let root = app.root_surface();
    let edit = keyboard::write(&app.focused_editor(before).unwrap(), "x", false);
    let modal = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    let dialog = app
        .open_surface(WindowAttributes::new().role(modal), panel)
        .id();
    assert_eq!(app.editor_key(root), None);
    assert!(app.focused_editor(before).is_none());
    let lent = app.surface_mut(dialog).expect("the dialog is open");
    assert_eq!(
        lent.editor_key(root),
        None,
        "blocked while the dialog is lent"
    );
    assert!(lent.focused_editor(before).is_none());
    drop(lent);
    let event = InputEvent::ImeEdit { key: before, edit };
    assert!(!app.takes(&event));
    app.handle_event(event.clone());
    assert_eq!(app.refused_editor_edits(), 1);

    app.set_surface_state(dialog, SurfaceState::Closed);
    assert_eq!(app.editor_key(root), Some(before));
    app.handle_event(event);
    assert_eq!(field.value.get(), "onex");
}

#[test]
fn the_edits_of_one_batch_are_one_undo_step() {
    let mut field = Field::input("");
    field.compose("teh");
    let batch = |field: &mut Field| {
        field.send(|view| keyboard::delete(view, 3, 0, TextUnit::Utf16));
        field.send(|view| {
            let mut edit = view.span().edit();
            edit.selection = (0, 0);
            edit.continues = true;
            edit
        });
        field.send(|view| {
            let mut edit = keyboard::write(view, "the ", false);
            edit.continues = true;
            edit
        });
    };
    field.mark(None);
    batch(&mut field);
    assert_eq!(field.value.get(), "the ");
    field.undo();
    assert_eq!(field.value.get(), "teh");
    field.undo();
    assert_eq!(field.value.get(), "");

    field.commit("teh");
    field.harness.type_text("x");
    let continued = |field: &mut Field| {
        field.send(|view| {
            let mut edit = keyboard::write(view, "yz", false);
            edit.continues = true;
            edit
        });
    };
    continued(&mut field);
    field.undo();
    assert_eq!(field.value.get(), "tehx", "a key ends the batch");
    continued(&mut field);
    field.undo();
    assert_eq!(field.value.get(), "tehx", "an undo ends the batch");
}

#[test]
fn a_desktop_composition_ends_the_batch_before_it() {
    let mut field = Field::input("");
    field.commit("ab");
    for text in ["x", ""] {
        field.harness.event(InputEvent::ImePreedit {
            text: text.into(),
            cursor: None,
        });
    }
    field.send(|view| {
        let mut edit = keyboard::write(view, "xyz", false);
        edit.continues = true;
        edit
    });
    assert_eq!(field.value.get(), "abxyz");
    field.undo();
    assert_eq!(field.value.get(), "ab");
}

#[test]
fn text_typed_or_pasted_over_the_whole_mark_ends_it() {
    let mut field = Field::input("cat");
    field.mark(Some(0..3));
    field.select(0, 3);
    let mut clipboard = MemoryClipboard::default();
    clipboard.set("dog".into());
    field.harness.app().set_clipboard(Box::new(clipboard));
    let paste = InputEvent::Clipboard(ClipboardAction::Paste);
    field.harness.event(paste);
    assert_eq!(field.span().composing(), None);
    field.compose("s");
    assert_eq!(field.value.get(), "dogs");
}

#[test]
fn updates_before_a_frame_leave_the_text_where_it_is_drawn() {
    let long = "one two three four five six seven eight nine ten eleven";
    let input = |value| {
        text_input(value)
            .width(px(60.0))
            .height(px(20.0))
            .into_any()
    };
    let mut field = Field::new(long, input);
    let near = |x| Point { x, y: 8.0 };
    field.select(0, 0);
    field.harness.frame();

    field.select(long.len(), long.len());
    field.harness.app().apply_updates();
    field.harness.click(near(1.0));
    assert!(field.span().selection().1 < 3, "drawn from its start");

    field.harness.frame();
    let longer = format!("{long} twelve");
    field.value.set(longer.clone());
    field.harness.app().apply_updates();
    assert_eq!(field.span().selection().1, longer.len());
    field.harness.click(near(12.0));
    assert!(field.span().selection().1 < 3, "drawn from its start");

    field.select(longer.len(), longer.len());
    field.harness.frame();
    field.harness.click(near(1.0));
    assert!(
        field.span().selection().1 > 20,
        "the frame scrolls to the caret"
    );
}

#[test]
fn a_repeated_deletion_by_the_input_method_is_one_undo_step() {
    let mut field = Field::input("");
    field.commit("word");
    for _ in 0..3 {
        field.send(|view| keyboard::delete(view, 1, 0, TextUnit::Utf16));
    }
    assert_eq!(field.value.get(), "w");
    field.undo();
    assert_eq!(field.value.get(), "word");
}

#[test]
fn one_edit_is_one_change_that_says_what_it_did() {
    let mut field = Field::input("one two");
    field.select(3, 3);
    let whole = Some(String::from("one two"));
    let origin = EditorOrigin::InputMethod;
    assert_eq!(
        field.take_seen(),
        [
            (
                EditorPhase::Will,
                EditorChangeKind::Selection,
                origin,
                false,
                whole.clone()
            ),
            (
                EditorPhase::Did,
                EditorChangeKind::Selection,
                origin,
                false,
                whole.clone()
            ),
        ]
    );
    field.commit("!");
    assert_eq!(
        field.take_seen(),
        [
            (
                EditorPhase::Will,
                EditorChangeKind::Text,
                origin,
                false,
                whole
            ),
            (
                EditorPhase::Did,
                EditorChangeKind::Text,
                origin,
                false,
                Some("one! two".into())
            ),
        ]
    );
}

#[test]
fn a_mark_stays_when_the_caret_leaves_it_and_follows_the_text() {
    let mut field = Field::input("one two three");
    field.mark(Some(4..7));
    assert_eq!(field.value.get(), "one two three");
    field.select(13, 13);
    assert_eq!(field.span().composing(), Some(4..7));

    field.send(|view| {
        let mut edit = view.span().edit();
        edit.replace = vec![(4..7, "2".into())];
        edit.selection = (11, 11);
        edit.composing = Some(4..5);
        edit
    });
    assert_eq!(field.value.get(), "one 2 three");
    assert_eq!(field.span().selection(), (11, 11));

    field.mark(Some(6..11));
    assert_eq!(field.value.get(), "one 2 three");

    field.select(0, 0);
    field.harness.type_text("a");
    assert_eq!(field.span().composing(), Some(7..12));
    field.select(8, 8);
    field.harness.type_text("b");
    assert_eq!(field.span().composing(), Some(7..13));
    field.undo();
    assert_eq!(field.span().composing(), Some(7..12));
}

#[test]
fn a_mark_ends_with_the_focus_and_its_text_stays_while_a_preedit_goes() {
    let mut field = Field::input("a");
    let id = field.key().node;
    field.compose("word");
    field.harness.app().clear_focus();
    assert!(field.harness.app().request_focus(id));
    assert_eq!(field.value.get(), "aword");
    assert_eq!(field.span().composing(), None);

    field.harness.event(InputEvent::ImePreedit {
        text: "gone".into(),
        cursor: None,
    });
    assert_eq!(field.value.get(), "aword");
    let len = field.span().len();
    assert_eq!(len, 5);
    assert_eq!(field.read(|view| view.text(0..5)).as_deref(), Some("aword"));
    field.harness.app().clear_focus();
    assert!(field.harness.app().request_focus(id));
    field.harness.frame();
    assert_eq!(field.value.get(), "aword");
}

#[test]
fn a_mark_is_underlined_until_it_ends() {
    let mut field = Field::input("word");
    field.harness.frame();
    let plain = field.harness.png();
    field.mark(Some(0..4));
    field.harness.frame();
    let marked = field.harness.png();
    assert_ne!(plain, marked);
    field.mark(None);
    field.harness.frame();
    assert_eq!(field.harness.png(), plain);
}

#[test]
fn a_line_break_is_adjusted_in_a_single_line_and_kept_in_an_area() {
    let mut field = Field::input("ab");
    field.select(1, 1);
    field.commit("x\r\ny");
    assert_eq!(field.value.get(), "ax yb");
    assert_eq!(field.span().selection(), (4, 4));
    let adjusted: Vec<_> = field.take_seen().iter().map(|seen| seen.3).collect();
    assert_eq!(adjusted, [false, false, false, true]);

    let mut area = Field::new("ab", |value| text_area(value).height(px(60.0)).into_any());
    area.commit("x\ny");
    assert_eq!(area.value.get(), "abx\ny");
    assert!(area.take_seen().iter().all(|seen| !seen.3));
}

#[test]
fn a_bound_value_a_key_and_an_assistive_technology_are_told_apart() {
    let mut field = Field::input("a");
    let id = field.key().node;
    field.compose("b");
    field.harness.type_text("c");
    assert!(field.harness.app().replace_selected_text(id, "d"));
    field.value.set("new".into());
    field.harness.frame();

    let did: Vec<_> = field
        .take_seen()
        .into_iter()
        .filter(|seen| seen.0 == EditorPhase::Did)
        .map(|seen| (seen.2, seen.4.unwrap()))
        .collect();
    assert_eq!(
        did,
        [
            (EditorOrigin::InputMethod, "ab".into()),
            (EditorOrigin::User, "abc".into()),
            (EditorOrigin::Accessibility, "abcd".into()),
            (EditorOrigin::App, "new".into()),
        ]
    );
    assert_eq!(field.span().composing(), None);
}

#[test]
fn a_finger_selects_as_the_person_and_keeps_the_mark() {
    let mut field = Field::input("hello brave");
    field.mark(Some(6..11));
    field.seen.borrow_mut().clear();
    let word = Point { x: 12.0, y: 10.0 };
    field.harness.touch_down(1, word);
    field.harness.advance(Duration::from_millis(500));
    field.harness.settle();
    assert_eq!(field.span().selection(), (0, 5));
    assert_eq!(field.span().composing(), Some(6..11));
    let seen = std::mem::take(&mut *field.seen.borrow_mut());
    assert!(!seen.is_empty());
    for (_, kind, origin, _, _) in seen {
        assert_eq!(
            (kind, origin),
            (EditorChangeKind::Selection, EditorOrigin::User)
        );
    }
    field.harness.touch_up(1, word);
}

#[test]
fn a_frame_that_changes_nothing_reports_nothing() {
    let mut field = Field::input("a");
    field.commit("b");
    field.harness.frame();
    field.take_seen();
    let key = field.key();
    field.value.set("ab".into());
    field.harness.frame();
    assert!(field.take_seen().is_empty());
    assert_eq!(field.key(), key);
}

#[test]
fn a_password_is_edited_by_positions_and_never_read() {
    for shown in [false, true] {
        let mut field = Field::new("a😀", move |value| {
            text_input(value)
                .password(move || !shown)
                .height(px(20.0))
                .into_any()
        });
        field.send(|view| keyboard::delete(view, 2, 0, TextUnit::Utf16));
        assert_eq!(field.value.get(), "a");
        field.undo();
        field.send(|view| keyboard::delete(view, 2, 0, TextUnit::CodePoint));
        assert_eq!(field.value.get(), "");

        field.value.set("secret".into());
        field.harness.frame();
        field.select(3, 6);
        field.commit("x");
        assert_eq!(field.value.get(), "secx");
        field.undo();
        field.select(2, 4);
        field.send(|view| keyboard::delete(view, 1, 1, TextUnit::Utf16));
        assert_eq!(field.value.get(), "scrt");
        assert_eq!(field.span().selection(), (1, 3));
        field.undo();
        assert_eq!(field.value.get(), "secret");
        field.mark(Some(3..6));
        field.compose("かな");
        assert_eq!(field.value.get(), "secかな");
        assert_eq!(field.span().composing(), Some(3..9));

        assert!(field.read(|view| view.is_sensitive()));
        assert_eq!(field.read(|view| view.text(0..1)), None);
        assert_eq!(field.read(|view| view.text_around(100)), None);
        assert!(field.take_seen().iter().all(|seen| seen.4.is_none()));
    }
}

#[test]
fn a_snapshot_leaves_a_preedit_out_and_holds_a_mark() {
    let area = |value| text_area(value).height(px(60.0)).into_any();
    let input = |value| text_input(value).height(px(20.0)).into_any();
    for build in [area as fn(RwSignal<String>) -> AnyElement, input] {
        let mut field = Field::new("日本", build);
        field.compose("語");
        let text = field.read(|view| view.text_around(100)).unwrap();
        assert_eq!((text.text(), text.cursor()), ("日本語", 9));
        let text = field.read(|view| view.text_around(7)).unwrap();
        assert_eq!((text.text(), text.start(), text.cursor()), ("本語", 3, 6));
        field.harness.event(InputEvent::ImePreedit {
            text: "preedit".into(),
            cursor: Some((7, 7)),
        });
        let text = field.read(|view| view.text_around(100)).unwrap();
        assert_eq!((text.text(), text.cursor()), ("日本語", 9));
        field.harness.event(InputEvent::ImePreedit {
            text: String::new(),
            cursor: None,
        });
        field.select(0, 9);
        assert_eq!(field.read(|view| view.text_around(8)), None);
    }

    let area = |value| {
        let area = text_area(value).sensitive(true);
        area.height(px(60.0)).into_any()
    };
    let password = |value| {
        let input = text_input(value).purpose(ImePurpose::Password);
        input.height(px(20.0)).into_any()
    };
    for build in [area as fn(RwSignal<String>) -> AnyElement, password] {
        let mut field = Field::new("quiet", build);
        assert_eq!(field.read(|view| view.text_around(100)), None);
        assert_eq!(field.read(|view| view.text(0..5)), None);
    }
}

#[test]
fn a_document_area_takes_the_same_edits() {
    let document = RwSignal::new(smudge_text::TextDocument::from("one"));
    let bound = document.clone();
    let mut field = Field::new("", move |_| {
        smudge_text::text_area_document(bound)
            .height(px(60.0))
            .into_any()
    });
    field.compose("two");
    assert_eq!(document.get().to_string(), "onetwo");
    field.undo();
    assert_eq!(document.get().to_string(), "one");
}

#[test]
fn the_transform_places_the_content_box_after_a_scroll() {
    let scrolled = RwSignal::new(Point::default());
    let offset = scrolled.clone();
    let mut field = Field::new("a", move |value| {
        panel()
            .height(px(100.0))
            .scroll_offset(move || offset.get())
            .child(
                panel()
                    .column()
                    .height(px(400.0))
                    .child(text_input(value).padding(px(4.0)).height(px(28.0))),
            )
            .into_any()
    });
    let corner =
        |field: &mut Field| field.read(|view| view.to_surface().map_point(Point::default()));
    assert_eq!(corner(&mut field), Point { x: 4.0, y: 4.0 });
    let rect = field.read(|view| view.to_surface().map_rect(Rect::new(5.0, 0.0, 7.0, 10.0)));
    assert_eq!(rect, Rect::new(9.0, 4.0, 11.0, 14.0));
    let anchor = field.harness.app().ime_area().unwrap();

    scrolled.set(Point { x: 0.0, y: 40.0 });
    field.harness.frame();
    assert_eq!(corner(&mut field), Point { x: 4.0, y: -36.0 });
    let moved = field.harness.app().ime_area().unwrap();
    assert_eq!(moved.y0 - anchor.y0, -40.0);
}

/// Returns the drawn caret of the field: the operation of the caret's size, and
/// the map from its coordinates to the window.
fn drawn_caret(field: &Field) -> (Rect, Affine) {
    let mut maps = vec![Affine::IDENTITY];
    let mut carets = Vec::new();
    for item in field.harness.list().items() {
        let map = *maps.last().expect("the list is balanced");
        match item {
            DisplayItem::PushOffset(by) | DisplayItem::PushPlace(by) => {
                maps.push(Affine::translation(*by).then(map));
            }
            DisplayItem::PushTransform(by) => maps.push(by.then(map)),
            DisplayItem::PopOffset | DisplayItem::PopPlace | DisplayItem::PopTransform => {
                maps.pop();
            }
            DisplayItem::Op(PaintOp::FillRect { rect, .. })
                if rect.width() <= 2.0 && rect.height() > 5.0 =>
            {
                carets.push((*rect, map));
            }
            _ => {}
        }
    }
    assert_eq!(carets.len(), 1, "one caret shows");
    carets[0]
}

fn assert_near(one: Rect, other: Rect) {
    let edges = |rect: Rect| [rect.x0, rect.y0, rect.x1, rect.y1];
    let apart = edges(one).into_iter().zip(edges(other));
    let near = apart.map(|(one, other)| (one - other).abs() < 0.05);
    assert!(
        near.into_iter().all(|near| near),
        "{one:?} is not {other:?}"
    );
}

/// Checks that everything which tells where the caret is agrees with where the
/// frame drew it.
///
/// Nothing draws a new frame in between, so a node that moves stays where it was.
fn check_turned_caret(field: &mut Field) {
    let caret = field.span().selection().1;
    let (rect, map) = drawn_caret(field);
    let drawn = map.rect(rect);
    let content = field.read(|view| view.caret_rect(view.caret()).expect("it is laid out"));
    let to_surface = field.read(|view| view.to_surface());
    assert_near(to_surface.map_rect(content), drawn);
    let around = field.harness.app().ime_area().expect("a focused field");
    assert_near(around.union(drawn), around);

    let middle = map.point(Point {
        x: (rect.x0 + rect.x1) / 2.0,
        y: (rect.y0 + rect.y1) / 2.0,
    });
    let back = to_surface.inverse_point(middle).expect("nothing is flat");
    assert!(
        content.x0 - 0.01 <= back.x
            && back.x <= content.x1 + 0.01
            && content.y0 <= back.y
            && back.y <= content.y1,
        "{back:?} is not in {content:?}"
    );
    let elsewhere = map.point(Point {
        x: rect.x0 - 12.0,
        y: (rect.y0 + rect.y1) / 2.0,
    });
    field.harness.click(elsewhere);
    assert_ne!(field.span().selection().1, caret);
    field.harness.click(middle);
    assert_eq!(field.span().selection().1, caret);

    let told = Rc::new(Cell::new(None));
    let tell = Rc::clone(&told);
    field.harness.app().set_editor_observer(move |event| {
        if event.phase == EditorPhase::Did {
            tell.set(Some(event.editor.to_surface()));
        }
    });
    field.harness.press_key(Key::ArrowLeft);
    assert_eq!(told.take(), Some(to_surface));
    field.harness.press_key(Key::ArrowRight);
    assert_eq!(field.span().selection().1, caret);
}

/// Moves the focus to the only field, with the caret inside of its text.
fn enter(field: &mut Field) {
    field.harness.press_key(Key::Tab);
    field.harness.press_key(Key::End);
    field.harness.press_key(Key::ArrowLeft);
    field.harness.settle();
}

fn turned(scale: f32) -> Transform {
    let turned = Transform::new().translate(40.0, 20.0);
    turned.rotate(30.0).scale(scale)
}

#[test]
fn a_field_inside_turned_nodes_knows_where_its_caret_is() {
    let grown = RwSignal::new(2.0);
    let scrolled = RwSignal::new(Point { x: 0.0, y: 12.0 });
    let (scale, offset) = (grown.clone(), scrolled.clone());
    let mut field = Field::new("turned", move |value| {
        let scale = scale.clone();
        let offset = offset.clone();
        panel()
            .width(px(90.0))
            .height(px(60.0))
            .transition(Spring::SMOOTH)
            .transform(move || turned(scale.get()))
            .child(
                panel()
                    .column()
                    .height(px(60.0))
                    .scroll_offset(move || offset.get())
                    .child(panel().height(px(20.0)).shrink(0.0))
                    .child(
                        text_input(value)
                            .padding(px(4.0))
                            .width(px(80.0))
                            .height(px(28.0))
                            .shrink(0.0),
                    )
                    .child(panel().height(px(200.0)).shrink(0.0)),
            )
            .into_any()
    });
    enter(&mut field);
    check_turned_caret(&mut field);
    scrolled.set(Point { x: 0.0, y: 5.0 });
    field.harness.frame();
    check_turned_caret(&mut field);

    let before = field.read(|view| view.to_surface());
    grown.set(1.2);
    field.harness.advance(Duration::from_millis(16));
    field.harness.advance(Duration::from_millis(32));
    let between = field.read(|view| view.to_surface());
    assert_ne!(between, before);
    check_turned_caret(&mut field);
}

#[test]
fn a_field_that_is_turned_itself_knows_where_its_caret_is() {
    let turned = RwSignal::new(30.0);
    let degrees = turned.clone();
    let mut field = Field::new("turned", move |value| {
        let degrees = degrees.clone();
        panel()
            .child(
                text_input(value)
                    .padding(px(4.0))
                    .width(px(80.0))
                    .height(px(28.0))
                    .transition(Spring::SMOOTH)
                    .transform(move || Transform::new().rotate(degrees.get()))
                    .transform_origin((0.0, 100.0)),
            )
            .into_any()
    });
    enter(&mut field);
    check_turned_caret(&mut field);
    turned.set(5.0);
    field.harness.advance(Duration::from_millis(16));
    field.harness.advance(Duration::from_millis(32));
    check_turned_caret(&mut field);
}

#[test]
fn a_field_that_is_scaled_to_nothing_has_no_way_back() {
    let wide = RwSignal::new(1.0);
    let scale = wide.clone();
    let mut field = Field::new("flat", move |value| {
        let scale = scale.clone();
        panel()
            .transform(move || Transform::new().scale_xy(scale.get(), 1.0))
            .child(text_input(value).height(px(28.0)))
            .into_any()
    });
    enter(&mut field);
    wide.set(0.0);
    field.harness.frame();
    let back = field.read(|view| view.to_surface().inverse_point(Point { x: 5.0, y: 5.0 }));
    assert_eq!(back, None);
}

#[test]
fn an_edit_that_meets_a_write_of_the_app_is_refused_and_the_write_holds() {
    let mut field = Field::input("");
    field.compose("hello");
    let key = field.key();
    let edit = field.read(|view| keyboard::write(&view, "x", true));
    field.value.set(String::new());
    field.take_seen();

    field.harness.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(field.value.get(), "");
    assert_eq!(field.harness.app().refused_editor_edits(), 1);
    let origins: Vec<_> = field.take_seen().iter().map(|seen| seen.2).collect();
    assert_eq!(origins, [EditorOrigin::App; 2]);

    field.compose("x");
    assert_eq!(field.value.get(), "x");
    field.harness.frame();
    assert_eq!(field.value.get(), "x");
}

#[test]
fn every_change_of_the_text_says_what_it_replaced() {
    let mut field = Field::input("one two");
    let replaced = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&replaced);
    field.harness.app().set_editor_observer(move |event| {
        if event.phase == EditorPhase::Did && event.kind == EditorChangeKind::Text {
            let replaced = event.replaced.clone().expect("a field always knows");
            log.borrow_mut().push((replaced.range, replaced.len));
        }
    });
    field.harness.type_text("é");
    field.undo();
    field.select(4, 7);
    field.commit("2");
    field.value.set("one 2 three".into());
    field.harness.frame();
    field.value.set("onè 2 three".into());
    field.harness.frame();
    field.value.set("".into());
    field.harness.frame();
    assert_eq!(
        replaced.take(),
        [
            (7..7, 2),
            (7..9, 0),
            (4..7, 1),
            (5..5, 6),
            (2..3, 2),
            (0..12, 0),
        ]
    );
}

#[test]
fn a_field_says_whether_it_takes_several_lines() {
    assert!(!Field::input("").read(|view| view.is_multiline()));
    let mut area = Field::new("", |value| text_area(value).height(px(40.0)).into_any());
    assert!(area.read(|view| view.is_multiline()));
}

#[test]
fn a_shortcut_still_runs_while_text_is_marked() {
    let mut field = Field::input("ab");
    field.compose("c");
    let control = Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    field
        .harness
        .press_key_with(Key::Character("a".into()), control);
    assert_eq!(field.span().selection(), (0, 3));
    assert_eq!(field.span().composing(), Some(2..3));
}

thread_local! {
    static FONTS: () = TextSystem::bundled_only().install();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn a_field_holds_what_a_model_of_it_holds(
        data in proptest::collection::vec(any::<u8>(), 0..240)
    ) {
        FONTS.with(|()| ());
        editor_model::run(&data);
    }
}
