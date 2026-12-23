//! The menu over the fields of the phone that the tests of the keyboard use.

use smudge_core::editor::{
    EditorChangeKind, EditorEdit, EditorLink, EditorSpan, EditorState, RangeRect, editor_change,
};
use smudge_core::input::TextTouch;
use smudge_core::paint::PaintOp;
use smudge_core::semantics::TextOffset;
use smudge_core::style::{Edges, Length, WritingDirection};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget};
use smudge_text::{SelectableExt, label, selection_scope};
use std::ops::Range;

use super::*;

const CUT: i32 = wire::MENU_CUT;
const COPY: i32 = wire::MENU_COPY;
const PASTE: i32 = wire::MENU_PASTE;
const ALL: i32 = wire::MENU_ALL;

impl Phone {
    /// Taps twice at a place, long after the tap before, and returns the items
    /// of the menu.
    fn double_tap(&mut self, x: f32, y: f32) -> i32 {
        self.time += 1_000_000_000;
        self.tap(x, y);
        self.tap(x, y);
        self.refresh();
        self.menu()
    }

    /// Rests a finger at a place, and returns the items of the menu.
    fn long_press(&mut self, x: f32, y: f32) -> i32 {
        self.time += 1_000_000_000;
        self.host.long_press(1);
        self.finger(wire::DOWN, x, y);
        thread::sleep(Duration::from_millis(2));
        self.refresh();
        self.finger(wire::UP, x, y);
        self.host.long_press(500);
        self.refresh();
        self.menu()
    }

    fn menu(&self) -> i32 {
        self.header(wire::MENU)
    }

    /// The edges of the text that the menu stands beside.
    fn beside(&self) -> [i32; 4] {
        [
            wire::MENU_LEFT,
            wire::MENU_TOP,
            wire::MENU_RIGHT,
            wire::MENU_BOTTOM,
        ]
        .map(|edge| self.header(edge))
    }

    /// Chooses an item, before Android has done anything for it.
    fn begin(&mut self, action: i32) {
        self.host.clipboard(1, wire::FROM_MENU, action, None);
    }

    fn choose(&mut self, action: i32, held: &str) -> Vec<Clip> {
        self.clip(wire::FROM_MENU, action, held).1
    }
}

/// A phone with one field that holds `text`.
fn one(text: &str) -> (Phone, RwSignal<String>) {
    let [value] = values([text]);
    let bound = value.clone();
    let phone = Phone::new(move || vec![field(&bound).into_any()]);
    phone.host.clip(true);
    (phone, value)
}

#[test]
fn the_menu_holds_what_the_field_and_the_clipboard_allow() {
    let texts = values([
        "one two", "", "se cret", "se cret", "se cret", "one two", "one two",
    ]);
    let fields = texts.clone();
    let mut phone = Phone::new(move || {
        let [plain, empty, masked, shown, sensitive, keys, area] = fields.clone();
        vec![
            field(&plain).into_any(),
            field(&empty).into_any(),
            field(&masked).password(true).into_any(),
            field(&shown).password(false).into_any(),
            field(&sensitive).sensitive(true).into_any(),
            field(&keys).purpose(ImePurpose::Password).into_any(),
            text_area(area).height(px(ROW / SCALE)).into_any(),
        ]
    });
    for has_text in [false, true] {
        phone.host.clip(has_text);
        let paste = if has_text { PASTE } else { 0 };
        for (row, word, beside) in [
            (0, CUT | COPY | ALL, ALL),
            (2, 0, 0),
            (3, ALL, ALL),
            (4, ALL, ALL),
            (5, ALL, ALL),
            (6, CUT | COPY | ALL, ALL),
        ] {
            let y = ROW * row as f32 + 20.0;
            phone.tap(390.0, y);
            phone.refresh();
            assert_eq!(phone.double_tap(10.0, y), word | paste, "a word in {row}");
            let whole = phone.connect();
            phone.call(whole, wire::SELECT_ALL, 0, 0);
            phone.refresh();
            assert_eq!(phone.menu(), word & !ALL | paste, "all of {row}");
            assert_eq!(phone.long_press(390.0, y), beside | paste, "beside {row}");
        }
        let empty = ROW + 20.0;
        phone.tap(390.0, empty);
        phone.refresh();
        assert_eq!(phone.double_tap(10.0, empty), 0, "two taps find no word");
        assert_eq!(phone.long_press(10.0, empty), paste, "an empty field");
    }
}

#[test]
fn each_item_does_what_it_says_in_one_step() {
    let (mut phone, value) = one("one two");
    phone.double_tap(10.0, 30.0);
    assert_eq!(phone.told(), [0, 3, -1, -1]);
    assert_eq!(phone.choose(services::WANTS_COPY, ""), took("one").1);
    assert_eq!((phone.told(), phone.menu()), ([3, 3, -1, -1], 0));

    phone.double_tap(10.0, 30.0);
    assert_eq!(phone.choose(services::WANTS_CUT, ""), took("one").1);
    assert_eq!((value.get().as_str(), phone.menu()), (" two", 0));
    phone.key(54, 0x1000, Some('z'));
    assert_eq!(value.get(), "one two");

    phone.double_tap(10.0, 30.0);
    assert_eq!(phone.choose(services::WANTS_PASTE, "six"), [Clip::Read]);
    assert_eq!((value.get().as_str(), phone.menu()), ("six two", 0));
    phone.key(54, 0x1000, Some('z'));
    assert_eq!(value.get(), "one two");

    phone.double_tap(10.0, 30.0);
    phone.choose(services::WANTS_ALL, "");
    phone.refresh();
    assert_eq!(phone.told(), [0, 7, -1, -1]);
    assert_eq!(
        phone.menu(),
        CUT | COPY | PASTE,
        "it stays for the next item"
    );
    phone.choose(services::CLOSED, "");
    assert_eq!((phone.told(), phone.menu()), ([7, 7, -1, -1], 0));
}

#[test]
fn an_empty_field_takes_a_paste_from_the_menu() {
    let (mut phone, value) = one("");
    assert_eq!(phone.long_press(200.0, 30.0), PASTE);
    phone.choose(services::WANTS_PASTE, "word");
    assert_eq!(value.get(), "word");
}

#[test]
fn a_copy_that_android_cannot_take_keeps_the_selection() {
    let (mut phone, _) = one(&"x".repeat(300 * 1024));
    let open = phone.double_tap(10.0, 30.0);
    assert_eq!(open, CUT | COPY | PASTE);
    assert_eq!(phone.choose(services::WANTS_COPY, ""), []);
    assert_eq!(phone.menu(), open);
}

#[test]
fn a_secret_is_neither_cut_nor_copied_from_the_menu() {
    let secrets: [fn(Element<TextInput>) -> Element<TextInput>; 4] = [
        |field| field.password(true),
        |field| field.password(false),
        |field| field.sensitive(true),
        |field| field.purpose(ImePurpose::Password),
    ];
    for secret in secrets {
        let [value] = values(["secret"]);
        let bound = value.clone();
        let mut phone = Phone::new(move || vec![secret(field(&bound)).into_any()]);
        phone.host.clip(true);
        assert_eq!(phone.double_tap(10.0, 30.0), PASTE);
        for action in [services::WANTS_COPY, services::WANTS_CUT] {
            assert_eq!(phone.choose(action, ""), []);
        }
        assert_eq!(value.get(), "secret");
        phone.choose(services::WANTS_PASTE, "new");
        assert_eq!(value.get(), "new");
    }
}

#[test]
fn an_item_does_nothing_once_its_menu_has_ended() {
    let actions = [
        services::WANTS_CUT,
        services::WANTS_COPY,
        services::WANTS_PASTE,
        services::WANTS_ALL,
        services::CLOSED,
    ];
    for action in actions {
        let (mut phone, value) = one("one two");
        assert_ne!(phone.double_tap(10.0, 30.0), 0);
        value.set("new text".into());
        assert_eq!(phone.choose(action, "held"), []);
        assert_eq!((value.get().as_str(), phone.menu()), ("new text", 0));

        let texts = values(["one two", "three four"]);
        let fields = texts.clone();
        let away = RwSignal::new(false);
        let focus = away.clone();
        let mut phone = Phone::new(move || {
            let focus = focus.clone();
            let next = field(&fields[1]).focus_when(move || focus.get());
            vec![field(&fields[0]).into_any(), next.into_any()]
        });
        phone.host.clip(true);
        phone.tap(10.0, ROW + 30.0);
        let next = phone.connect();
        phone.call(next, wire::SELECT, 2, 4);
        phone.double_tap(10.0, 30.0);
        away.set(true);
        assert_eq!(phone.choose(action, "held"), [], "the focus moved");
        assert_eq!(texts.map(|text| text.get()), ["one two", "three four"]);
        assert_eq!(phone.told()[..2], [2, 4]);

        let (mut phone, value) = one("one two");
        phone.double_tap(10.0, 30.0);
        phone.host.focus(1, false);
        phone.host.stopped(1);
        assert_eq!(phone.menu(), 0, "nothing shows the app");
        assert_eq!(phone.choose(action, "held"), []);
        assert_eq!(value.get(), "one two");
        if action != services::CLOSED {
            phone.host.started(1);
            phone.host.focus(1, true);
            phone.refresh();
            assert_eq!(phone.told(), [0, 3, -1, -1]);
            assert_ne!(phone.menu(), 0, "the person came back");
        }
    }
}

#[test]
fn a_paste_from_the_menu_reads_nothing_into_a_changed_field() {
    let (mut phone, value) = one("one two");
    phone.double_tap(10.0, 30.0);
    phone.begin(services::WANTS_PASTE);
    value.set("new text".into());
    phone.follow("late");
    assert_eq!(value.get(), "new text");

    let (mut phone, value) = one("one two");
    phone.double_tap(10.0, 30.0);
    let keyboard = phone.connect();
    phone.begin(services::WANTS_PASTE);
    phone.call(keyboard, wire::SELECT, 4, 7);
    phone.follow("late");
    assert_eq!(value.get(), "one two");
}

/// What an app keeps for an editor of its own, which wants the menu while
/// `wants` is set.
#[derive(Clone, Default)]
struct Own(Rc<OwnState>);

#[derive(Default)]
struct OwnState {
    selection: Cell<(usize, usize)>,
    wants: Cell<bool>,
    link: EditorLink,
}

impl Own {
    fn select(&self, selection: (usize, usize)) {
        editor_change(&mut self.clone(), EditorChangeKind::Selection, |own| {
            own.0.selection.set(selection);
        });
    }
}

impl EditorState for Own {
    fn editor_link(&self) -> &EditorLink {
        &self.0.link
    }

    fn editor_span(&self) -> EditorSpan {
        EditorSpan::new(7, self.0.selection.get(), None).unwrap_or_default()
    }

    fn editor_boundary(&self, _byte: usize) -> bool {
        true
    }

    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
        visit(&"one two"[range]);
    }

    fn caret_rect(&self, at: TextOffset) -> Option<Rect> {
        let x = at.byte as f32 * 8.0;
        Some(Rect::new(x, 0.0, x + 1.0, 20.0))
    }

    fn range_rects(&self, range: Range<usize>, out: &mut Vec<RangeRect>) {
        let edges = [range.start, range.end].map(|byte| byte as f32 * 8.0);
        let rect = Rect::new(edges[0], 0.0, edges[1], 20.0);
        out.push(RangeRect::new(rect, WritingDirection::LeftToRight));
    }
}

impl Widget for Own {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn editor_state(&self) -> Option<&dyn EditorState> {
        Some(self)
    }

    fn apply_editor_edit(&mut self, edit: &EditorEdit) -> Option<Dirty> {
        self.select(edit.selection);
        Some(Dirty::Paint)
    }

    fn text_touch(&self) -> TextTouch {
        if self.0.wants.get() {
            TextTouch::Menu
        } else {
            TextTouch::Idle
        }
    }
}

/// A phone with an editor of its own that selects a word and wants the menu.
fn own() -> (Phone, Own) {
    let own = Own::default();
    let widget = own.clone();
    let mut phone = Phone::new(move || {
        let element = Element::new(widget.clone()).height(px(20.0));
        vec![element.focusable().autofocus().into_any()]
    });
    own.select((0, 3));
    own.0.wants.set(true);
    phone.host.clip(true);
    phone.refresh();
    (phone, own)
}

#[test]
fn an_item_counts_only_for_the_state_it_was_shown_for() {
    let (mut phone, own) = own();
    assert_eq!(phone.menu(), CUT | COPY | PASTE | ALL);
    own.select((4, 7));
    phone.choose(services::WANTS_ALL, "");
    assert_eq!(phone.told()[..2], [4, 7]);
    phone.choose(services::WANTS_ALL, "");
    assert_eq!(phone.told()[..2], [0, 7]);
}

#[test]
fn a_closed_menu_stays_closed_until_the_field_asks_anew() {
    let (mut phone, own) = own();
    phone.choose(services::CLOSED, "");
    assert_eq!((phone.told(), phone.menu()), ([3, 3, -1, -1], 0));
    phone.refresh();
    assert_eq!(phone.menu(), 0);
    own.0.wants.set(false);
    phone.refresh();
    own.0.wants.set(true);
    phone.refresh();
    assert_eq!(phone.menu(), PASTE | ALL);
}

#[test]
fn a_copy_ends_only_the_selection_that_the_clipboard_took() {
    let (mut phone, _) = one("one two");
    let open = phone.double_tap(10.0, 30.0);
    phone.begin(services::WANTS_COPY);
    assert_eq!(phone.host.service(), services::COPY);
    phone.refresh();
    assert_eq!((phone.told(), phone.menu()), ([0, 3, -1, -1], open));

    let keyboard = phone.connect();
    phone.begin(services::WANTS_COPY);
    phone.call(keyboard, wire::SELECT, 4, 7);
    assert_eq!(phone.follow(""), took("one").1);
    assert_eq!((phone.told(), phone.menu()), ([4, 7, -1, -1], open));
}

#[test]
fn the_menu_ends_with_the_size_of_the_view_and_with_the_view() {
    let (mut phone, _) = one("one two");
    phone.double_tap(10.0, 30.0);
    phone.host.resized(1, 800, 400, SCALE);
    phone.refresh();
    assert_eq!((phone.menu(), phone.told()[..2] == [0, 3]), (0, true));

    assert_ne!(phone.double_tap(10.0, 30.0), 0);
    phone.host.focus(1, false);
    assert_eq!(phone.menu(), 0, "another window has the focus");
    phone.host.focus(1, true);
    phone.refresh();
    assert_ne!(phone.menu(), 0);

    phone.host.create(2, 800, 400, SCALE);
    phone.host.started(2);
    phone.host.focus(2, true);
    phone.host.frame(2, phone.time);
    assert_eq!((phone.menu(), phone.told()[..2] == [0, 3]), (0, true));
}

#[test]
fn the_menu_stands_beside_the_part_of_the_selection_that_shows() {
    let [value, tall] = values(["one two", &"line of words\n".repeat(60)]);
    let gone = RwSignal::new(0.0);
    let offset = gone.clone();
    let mut phone = Phone::new(move || {
        let offset = offset.clone();
        let page = panel()
            .column()
            .absolute()
            .inset(move || Edges {
                left: px(0.0),
                top: px(-offset.get()),
                ..Edges::all(Length::auto())
            })
            .width(px(200.0))
            .child(field(&value))
            .child(panel().height(px(100.0)))
            .child(text_area(tall.clone()).height(px(1200.0)));
        vec![panel().height(px(400.0)).clip(true).child(page).into_any()]
    });
    phone.host.clip(true);
    phone.double_tap(10.0, 30.0);
    let [left, top, right, bottom] = phone.beside();
    assert!((0..=2).contains(&left) && right > 20 && right < 80);
    assert!(top >= 0 && bottom > 40 + 30 && bottom < 60 + 40);
    for (keyboard, wanted) in [(800 - 70, 70), (0, bottom)] {
        let bars = Edges {
            top: 0,
            right: 0,
            bottom: 0,
            left: 0,
        };
        phone.host.insets(1, bars, keyboard, false);
        phone.refresh();
        assert_eq!(phone.beside(), [left, top, right, wanted]);
    }

    let scroll = |phone: &mut Phone, to: f32| {
        gone.set(to);
        phone.refresh();
    };
    scroll(&mut phone, 5.0);
    assert_eq!(phone.beside(), [left, 0.max(top - 10), right, bottom - 10]);
    scroll(&mut phone, 40.0);
    assert_eq!(phone.menu(), 0, "the field is out of sight");
    scroll(&mut phone, 0.0);
    assert_eq!(phone.beside(), [left, top, right, bottom]);

    let bars = Edges {
        top: 40,
        right: 0,
        bottom: 60,
        left: 0,
    };
    phone.host.insets(1, bars, 300, false);
    scroll(&mut phone, 400.0);
    phone.double_tap(10.0, 200.0);
    phone.choose(services::WANTS_ALL, "");
    scroll(&mut phone, 500.0);
    let [left, top, right, bottom] = phone.beside();
    assert_eq!((left, top, right), (0, 40, 400), "below the bar");
    assert_eq!(bottom, 800 - 300, "above the keyboard");
    let start = [wire::MENU_TEXT_X, wire::MENU_TEXT_Y];
    let [x, y] = start.map(|place| phone.header(place));
    scroll(&mut phone, 600.0);
    assert_eq!(phone.beside(), [left, top, right, bottom]);
    assert_eq!(start.map(|place| phone.header(place)), [x, y - 200]);
}

#[test]
fn the_menu_stands_beside_all_of_a_selection_in_two_directions() {
    let (mut phone, _) = one("abc \u{5d0}\u{5d1}\u{5d2}\u{5d3} def");
    phone.double_tap(10.0, 30.0);
    let keyboard = phone.connect();
    phone.call(keyboard, wire::SELECT, 0, 8);
    let whole = phone.beside();
    phone.call(keyboard, wire::SELECT, 0, 6);
    assert_ne!(phone.menu(), 0);
    assert_eq!(phone.beside(), whole, "it starts at the right of the word");
}

#[test]
fn the_phone_answers_a_finger_that_moves_an_end() {
    let (mut phone, _) = one("one two three");
    phone.double_tap(10.0, 30.0);
    assert!(!phone.asks(wire::TICK));
    let [_, _, end, bottom] = phone.beside();
    let (x, y) = (end as f32 + 10.0, bottom as f32 - 15.0);
    phone.time += 1_000_000_000;
    phone.finger(wire::DOWN, x, y);
    assert_eq!(phone.menu(), 0, "it waits for the finger");
    phone.finger(wire::MOVED, x + 60.0, y);
    assert!(phone.asks(wire::TICK));
    phone.finger(wire::MOVED, x + 61.0, y);
    assert!(!phone.asks(wire::TICK));
    phone.finger(wire::UP, x + 61.0, y);
    assert_eq!(phone.menu(), CUT | COPY | PASTE | ALL);
}

/// A phone with a selection over two lines of text above a field.
fn page() -> (Phone, RwSignal<String>) {
    let (phone, value, _) = changing_page();
    (phone, value)
}

/// The same with the keys that its selection goes over.
fn changing_page() -> (Phone, RwSignal<String>, RwSignal<Rc<[usize]>>) {
    let [value] = values(["six"]);
    let bound = value.clone();
    let keys = RwSignal::new(Rc::<[usize]>::from([0, 1]));
    let order = keys.clone();
    let phone = Phone::new(move || {
        let order = order.clone();
        let lines = ["one two", "three", "four", "five"];
        let line = move |key: usize| label(lines[key]).selectable(key).height(px(ROW / SCALE));
        let page = selection_scope(
            move || order.get(),
            move |key| lines[*key].to_owned(),
            move || panel().column().child(line(0)).child(line(1)),
        );
        vec![page.into_any(), field(&bound).into_any()]
    });
    phone.host.clip(true);
    (phone, value, keys)
}

#[test]
fn text_outside_of_a_field_is_only_copied_from_the_menu() {
    let (mut phone, value) = page();
    for open in [Phone::double_tap, Phone::long_press] {
        assert_eq!(open(&mut phone, 10.0, 10.0), COPY | ALL);
        for action in [services::WANTS_CUT, services::WANTS_PASTE] {
            assert_eq!(phone.choose(action, "held"), []);
        }
        assert_eq!(phone.menu(), COPY | ALL);
        assert_eq!(phone.choose(services::WANTS_COPY, ""), took("one").1);
        assert_eq!(phone.menu(), 0, "the copy ends it");
        assert_eq!(phone.choose(services::WANTS_COPY, ""), []);
    }
    phone.long_press(10.0, 10.0);
    phone.choose(services::WANTS_ALL, "");
    phone.refresh();
    assert_eq!(phone.menu(), COPY, "all of it is selected");
    assert_eq!(
        phone.choose(services::WANTS_COPY, ""),
        took("one two\nthree").1
    );
    assert_eq!(value.get(), "six");
    phone.tap(390.0, ROW * 2.0 + 20.0);
    phone.refresh();
    assert_eq!(phone.double_tap(10.0, ROW * 2.0 + 20.0), CUT | COPY | PASTE);
}

#[test]
fn closing_the_menu_over_text_outside_of_a_field_selects_nothing() {
    let (mut phone, _) = page();
    phone.long_press(10.0, 10.0);
    phone.choose(services::CLOSED, "");
    phone.refresh();
    assert_eq!(phone.menu(), 0);
    assert_eq!(phone.clip(wire::FROM_KEYS, services::WANTS_COPY, "").1, []);
    assert_eq!(phone.long_press(10.0, 10.0), COPY | ALL, "a new one opens");
}

#[test]
fn a_copy_leaves_another_selection_outside_of_a_field() {
    let (mut phone, _) = page();
    phone.long_press(10.0, 10.0);
    phone.begin(services::WANTS_COPY);
    phone.begin(services::WANTS_ALL);
    assert_eq!(phone.follow(""), took("one").1);
    assert_eq!(phone.menu(), COPY);
    let all = took("one two\nthree").1;
    assert_eq!(phone.choose(services::WANTS_COPY, ""), all);
}

#[test]
fn a_late_copy_leaves_what_is_selected_after_text_went_away() {
    let (mut phone, _, keys) = changing_page();
    phone.long_press(10.0, 10.0);
    phone.choose(services::WANTS_ALL, "");
    phone.begin(services::WANTS_COPY);
    keys.set(Rc::from([0]));
    phone.refresh();
    assert_eq!(phone.follow(""), took("one two\nthree").1);
    assert_eq!(phone.menu(), COPY);
    let left = took("one two").1;
    assert_eq!(phone.choose(services::WANTS_COPY, ""), left);
}

#[test]
fn a_late_copy_leaves_a_selection_whose_middle_changed() {
    let cases: [(&[usize], &[usize], &str); 4] = [
        (&[0, 2, 1], &[0, 1], "one two\nthree"),
        (&[0, 1], &[0, 2, 1], "one two\nfour\nthree"),
        (&[0, 2, 3, 1], &[0, 3, 2, 1], "one two\nfive\nfour\nthree"),
        (&[0, 2, 1], &[0, 3, 1], "one two\nfive\nthree"),
    ];
    for (before, after, left) in cases {
        let (mut phone, _, keys) = changing_page();
        keys.set(Rc::from(before));
        phone.refresh();
        phone.long_press(10.0, 10.0);
        phone.choose(services::WANTS_ALL, "");
        phone.begin(services::WANTS_COPY);
        keys.set(Rc::from(after));
        phone.refresh();
        phone.follow("");
        assert_eq!(phone.menu(), COPY, "{after:?}");
        assert_eq!(phone.choose(services::WANTS_COPY, ""), took(left).1);
    }
}

#[test]
fn the_menu_moves_with_text_that_scrolls_by_exactly_one_row() {
    let offset = RwSignal::new(0.0);
    let gone = offset.clone();
    let mut phone = Phone::new(move || {
        let offset = offset.clone();
        let page = selection_scope(
            || Rc::from([0usize, 1, 2, 3]),
            |_| "one two".to_owned(),
            move || {
                let offset = offset.clone();
                let rows = (0..4usize).fold(panel().column(), |rows, key| {
                    rows.child(label("one two").selectable(key).height(px(ROW / SCALE)))
                });
                rows.absolute().inset(move || Edges {
                    left: px(0.0),
                    top: px(-offset.get()),
                    ..Edges::all(Length::auto())
                })
            },
        );
        let height = px(2.0 * ROW / SCALE);
        vec![page.width(px(200.0)).height(height).clip(true).into_any()]
    });
    phone.host.clip(true);
    phone.long_press(10.0, 10.0);
    phone.choose(services::WANTS_ALL, "");
    phone.refresh();
    let start = |phone: &Phone| [wire::MENU_TEXT_X, wire::MENU_TEXT_Y].map(|at| phone.header(at));
    let (before, beside) = (start(&phone), phone.beside());
    phone.refresh();
    assert_eq!(start(&phone), before, "nothing scrolls");
    gone.set(ROW / SCALE);
    phone.refresh();
    assert_eq!(phone.beside(), beside);
    assert_ne!(start(&phone), before);
}

#[test]
fn a_finger_that_moves_an_end_outside_of_a_field_ticks_and_moves_the_menu() {
    let (mut phone, _) = page();
    phone.long_press(10.0, 10.0);
    assert!(!phone.asks(wire::TICK));
    let [_, top, end, bottom] = phone.beside();
    let (x, y) = (end as f32 + 10.0, bottom as f32 - 15.0);
    phone.time += 1_000_000_000;
    phone.finger(wire::DOWN, x, y);
    assert_eq!(phone.menu(), 0, "it waits for the finger");
    phone.finger(wire::MOVED, x + 40.0, y);
    assert!(phone.asks(wire::TICK));
    phone.finger(wire::MOVED, x + 41.0, y);
    assert!(!phone.asks(wire::TICK));
    phone.finger(wire::UP, x + 41.0, y);
    phone.refresh();
    assert!(!phone.asks(wire::TICK));
    assert_eq!(phone.menu(), COPY | ALL);
    let now = phone.beside();
    assert_eq!((now[1], now[3]), (top, bottom));
    assert!(now[2] > end, "{now:?} {end}");
    phone.host.focus(1, false);
    assert_eq!(phone.menu(), 0, "another window has the focus");
    phone.host.focus(1, true);
    phone.refresh();
    assert_eq!(phone.menu(), COPY | ALL);
    let bars = Edges {
        top: 180,
        right: 0,
        bottom: 0,
        left: 0,
    };
    phone.host.insets(1, bars, 0, false);
    phone.refresh();
    assert_eq!(phone.menu(), 0, "a bar covers the text");
}
