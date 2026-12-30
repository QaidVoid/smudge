//! The calendar and the fields for dates and times, by keyboard, pointer,
//! touch and screen reader.

use smudge_core::geometry::{Point, Size};
use smudge_core::input::{Handled, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, WritingDirection};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{
    CalendarExt, CalendarLocale, Date, HourCycle, Time, Weekday, button, calendar, date_field,
    time_field,
};

fn date(year: i32, month: u32, day: u32) -> Option<Date> {
    let date = Date::new(year, month, day);
    assert!(date.is_some());
    date
}

fn nodes(harness: &mut Harness, role: Role) -> Vec<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().filter(|node| node.role == role).collect()
}

fn named(harness: &mut Harness, name: &str) -> SemanticsNode {
    let nodes = harness.app().semantics_nodes();
    let found = nodes
        .into_iter()
        .find(|node| node.label.as_deref() == Some(name));
    found.unwrap_or_else(|| panic!("{name} shows"))
}

/// The name of the cell that the keys act on.
fn active(harness: &mut Harness) -> String {
    let id = harness.app().active_descendant().expect("an active cell");
    let nodes = harness.app().semantics_nodes();
    let node = nodes.into_iter().find(|node| node.id == id);
    node.and_then(|node| node.label).expect("a name")
}

fn center(node: &SemanticsNode) -> Point {
    Point {
        x: (node.bounds.x0 + node.bounds.x1) / 2.0,
        y: (node.bounds.y0 + node.bounds.y1) / 2.0,
    }
}

fn press(harness: &mut Harness, key: Key) {
    harness.press_key(key);
    harness.settle();
}

fn click(harness: &mut Harness, name: &str) {
    let at = center(&named(harness, name));
    harness.click(at);
    harness.settle();
}

fn write(harness: &mut Harness, text: &str) {
    harness.type_text(text);
    harness.settle();
}

/// A calendar with weeks from `first` that has the focus.
fn month(
    value: &RwSignal<Option<Date>>,
    first: &RwSignal<Weekday>,
    direction: WritingDirection,
) -> Harness {
    TextSystem::bundled_only().install();
    let (value, first) = (value.clone(), first.clone());
    let mut harness = Harness::new(320.0, 320.0, 1.0, move || {
        let days = calendar(value).today(|| date(2026, 3, 12)).locale(move || {
            let mut locale = CalendarLocale::default();
            locale.first_weekday = first.get();
            locale
        });
        panel()
            .align_items(Align::Start)
            .writing_direction(direction)
            .child(days)
    });
    harness.settle();
    for _ in 0..4 {
        press(&mut harness, Key::Tab);
    }
    harness
}

fn from_monday(value: &RwSignal<Option<Date>>) -> Harness {
    let first = RwSignal::new(Weekday::Monday);
    month(value, &first, WritingDirection::LeftToRight)
}

#[test]
fn weeks_start_with_the_day_that_the_app_says() {
    let first = RwSignal::new(Weekday::Monday);
    let value = RwSignal::new(date(2026, 3, 9));
    let mut harness = month(&value, &first, WritingDirection::LeftToRight);
    let shows = |harness: &mut Harness| {
        let heading = nodes(harness, Role::ColumnHeader)[0].label.clone();
        let cells = nodes(harness, Role::Cell);
        assert_eq!(cells.len(), 42);
        (heading, cells[0].label.clone())
    };
    let expected = |a: &str, b: &str| (Some(a.to_owned()), Some(b.to_owned()));
    assert_eq!(
        shows(&mut harness),
        expected("Monday", "Monday 23 February 2026")
    );
    first.set(Weekday::Sunday);
    harness.settle();
    assert_eq!(
        shows(&mut harness),
        expected("Sunday", "Sunday 1 March 2026")
    );
    first.set(Weekday::Saturday);
    harness.settle();
    assert_eq!(
        shows(&mut harness),
        expected("Saturday", "Saturday 28 February 2026")
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn the_keys_walk_the_days_and_enter_picks_one() {
    let value = RwSignal::new(date(2026, 3, 9));
    let mut harness = from_monday(&value);
    assert_eq!(active(&mut harness), "Monday 9 March 2026");
    for (key, wanted) in [
        (Key::ArrowRight, "Tuesday 10 March 2026"),
        (Key::ArrowDown, "Tuesday 17 March 2026"),
        (Key::Home, "Monday 16 March 2026"),
        (Key::End, "Sunday 22 March 2026"),
        (Key::ArrowLeft, "Saturday 21 March 2026"),
        (Key::PageUp, "Saturday 21 February 2026"),
        (Key::ArrowDown, "Saturday 28 February 2026"),
        (Key::ArrowRight, "Sunday 1 March 2026"),
        (Key::ArrowUp, "Sunday 22 February 2026"),
        (Key::PageDown, "Sunday 22 March 2026"),
    ] {
        press(&mut harness, key);
        assert_eq!(active(&mut harness), wanted);
    }
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::PageUp, shift);
    harness.settle();
    assert_eq!(active(&mut harness), "Saturday 22 March 2025");
    assert_eq!(value.get(), date(2026, 3, 9), "moving picks nothing");
    press(&mut harness, Key::Enter);
    assert_eq!(value.get(), date(2025, 3, 22));
    harness.assert_matches_full_repaint();

    value.set(date(2030, 1, 1));
    harness.settle();
    assert_eq!(active(&mut harness), "Tuesday 1 January 2030");
}

#[test]
fn enter_on_the_picked_day_goes_on_to_what_is_around_the_calendar() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(date(2026, 3, 9));
    let accepted = RwSignal::new(0);
    let (days, accept) = (value.clone(), accepted.clone());
    let mut harness = Harness::new(320.0, 320.0, 1.0, move || {
        panel()
            .on_unhandled_key(move |event| {
                if event.key != Key::Enter {
                    return Handled::No;
                }
                accept.update(|count| *count += 1);
                Handled::Yes
            })
            .child(calendar(days))
    });
    harness.settle();
    click(&mut harness, "Tuesday 10 March 2026");
    press(&mut harness, Key::ArrowRight);
    press(&mut harness, Key::Enter);
    assert_eq!(value.get(), date(2026, 3, 11));
    assert_eq!(accepted.get(), 0, "this Enter picks the day");
    press(&mut harness, Key::Enter);
    assert_eq!(accepted.get(), 1);
}

#[test]
fn the_arrows_follow_the_reading_direction() {
    let value = RwSignal::new(date(2026, 3, 9));
    let first = RwSignal::new(Weekday::Monday);
    let mut harness = month(&value, &first, WritingDirection::RightToLeft);
    press(&mut harness, Key::ArrowLeft);
    assert_eq!(active(&mut harness), "Tuesday 10 March 2026");
    let (ninth, tenth) = (
        center(&named(&mut harness, "Monday 9 March 2026")),
        center(&named(&mut harness, "Tuesday 10 March 2026")),
    );
    assert!(tenth.x < ninth.x);
}

#[test]
fn the_first_and_the_last_day_there_are_end_the_walk() {
    let value = RwSignal::new(date(1, 1, 1));
    let mut harness = from_monday(&value);
    for key in [Key::ArrowLeft, Key::ArrowUp, Key::PageUp] {
        press(&mut harness, key);
        assert_eq!(active(&mut harness), "Monday 1 January 1");
    }
    value.set(date(9999, 12, 31));
    harness.settle();
    for key in [Key::ArrowRight, Key::ArrowDown, Key::PageDown] {
        press(&mut harness, key);
        assert_eq!(active(&mut harness), "Friday 31 December 9999");
    }
}

#[test]
fn the_first_month_there_is_keeps_its_columns() {
    let value = RwSignal::new(date(1, 1, 1));
    let first = RwSignal::new(Weekday::Sunday);
    let mut harness = month(&value, &first, WritingDirection::LeftToRight);
    let (first, below) = (
        named(&mut harness, "Monday 1 January 1").bounds,
        named(&mut harness, "Monday 8 January 1").bounds,
    );
    assert_eq!((first.x0, first.x1), (below.x0, below.x1));
}

#[test]
fn a_screen_reader_hears_today_and_the_picked_day_apart() {
    let value = RwSignal::new(date(2026, 3, 9));
    let mut harness = from_monday(&value);
    let cells = nodes(&mut harness, Role::Cell);
    let of = |told: &dyn Fn(&SemanticsNode) -> bool| -> Vec<_> {
        let found = cells.iter().filter(|cell| told(cell));
        found.filter_map(|cell| cell.label.as_deref()).collect()
    };
    assert_eq!(
        of(&|cell| cell.selected == Some(true)),
        ["Monday 9 March 2026"]
    );
    assert_eq!(
        of(&|cell| cell.description.as_deref() == Some("Today")),
        ["Thursday 12 March 2026"]
    );
}

#[test]
fn the_buttons_go_by_months_and_say_which_shows() {
    let value = RwSignal::new(date(2026, 1, 31));
    let mut harness = from_monday(&value);
    harness.app().take_a11y_changes();
    click(&mut harness, "Next month");
    named(&mut harness, "February 2026");
    let changes = harness.app().take_a11y_changes();
    assert_eq!(changes.announcements[0].message, "February 2026");
    click(&mut harness, "Previous month");
    click(&mut harness, "Previous month");
    named(&mut harness, "December 2025");
    assert_eq!(value.get(), date(2026, 1, 31));

    click(&mut harness, "Friday 5 December 2025");
    assert_eq!(value.get(), date(2025, 12, 5));
}

#[test]
fn the_name_of_the_month_opens_the_months_of_the_year() {
    let value = RwSignal::new(date(2026, 3, 31));
    let mut harness = from_monday(&value);
    click(&mut harness, "March 2026");
    let cells = nodes(&mut harness, Role::Cell);
    assert_eq!(cells.len(), 12, "the days are gone for a screen reader");
    click(&mut harness, "Next year");
    named(&mut harness, "2027");
    click(&mut harness, "June");
    named(&mut harness, "June 2027");
    assert_eq!(value.get(), date(2026, 3, 31), "a month is no day yet");

    click(&mut harness, "June 2027");
    press(&mut harness, Key::Tab);
    press(&mut harness, Key::Tab);
    assert_eq!(active(&mut harness), "June");
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowLeft);
    assert_eq!(active(&mut harness), "August");
    press(&mut harness, Key::Enter);
    assert_eq!(active(&mut harness), "Monday 30 August 2027");
}

#[test]
fn only_the_days_that_the_app_allows_can_be_picked() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(date(2026, 3, 9));
    let picked = value.clone();
    let mut harness = Harness::new(320.0, 320.0, 1.0, move || {
        calendar(picked).allowed(|date| date.weekday() != Weekday::Sunday)
    });
    harness.settle();
    assert!(named(&mut harness, "Sunday 15 March 2026").disabled);
    click(&mut harness, "Sunday 15 March 2026");
    assert_eq!(value.get(), date(2026, 3, 9));
    click(&mut harness, "Saturday 14 March 2026");
    assert_eq!(value.get(), date(2026, 3, 14));
    press(&mut harness, Key::ArrowRight);
    press(&mut harness, Key::Enter);
    assert_eq!(value.get(), date(2026, 3, 14));
}

/// A window with a field for a date and one for a time, of which the first has
/// the focus.
fn fields(day: &RwSignal<Option<Date>>, time: &RwSignal<Option<Time>>) -> Harness {
    TextSystem::bundled_only().install();
    let (day, time) = (day.clone(), time.clone());
    let locale = || {
        let mut locale = CalendarLocale::default();
        locale.short_date = "{dd}.{mm}.{yyyy}".into();
        locale.months[2] = "März".into();
        locale.weekdays[0] = "Montag".into();
        locale.hour_cycle = HourCycle::Hours12;
        locale
    };
    let mut harness = Harness::new(330.0, 440.0, 1.0, move || {
        panel()
            .column()
            .align_items(Align::Start)
            .child(date_field(day).locale(locale).accessible_label("Day"))
            .child(time_field(time).locale(locale).accessible_label("Time"))
            .child(button("After"))
    });
    harness.settle();
    press(&mut harness, Key::Tab);
    harness
}

fn text(harness: &mut Harness, name: &str) -> String {
    named(harness, name).value.unwrap_or_default()
}

fn erase(harness: &mut Harness) {
    let all = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character("a".into()), all);
    press(harness, Key::Backspace);
}

#[test]
fn a_typed_date_is_taken_on_enter_and_when_the_focus_leaves() {
    let (day, time) = (RwSignal::new(date(2026, 3, 9)), RwSignal::new(None));
    let mut harness = fields(&day, &time);
    assert_eq!(text(&mut harness, "Day"), "09.03.2026");
    erase(&mut harness);
    write(&mut harness, "1.4.2026");
    assert_eq!(day.get(), date(2026, 3, 9), "not while typing");
    press(&mut harness, Key::Enter);
    assert_eq!(day.get(), date(2026, 4, 1));
    assert_eq!(text(&mut harness, "Day"), "01.04.2026");

    erase(&mut harness);
    write(&mut harness, "31.4.2026");
    press(&mut harness, Key::Tab);
    assert_eq!(day.get(), date(2026, 4, 1), "there is no such day");
    assert_eq!(text(&mut harness, "Day"), "01.04.2026");

    day.set(date(2027, 1, 2));
    harness.settle();
    assert_eq!(text(&mut harness, "Day"), "02.01.2027");
    let at = center(&named(&mut harness, "Day"));
    harness.click(at);
    erase(&mut harness);
    press(&mut harness, Key::Tab);
    assert_eq!(day.get(), None);
}

#[test]
fn the_calendar_of_a_field_picks_a_day_and_gives_the_focus_back() {
    let (day, time) = (RwSignal::new(date(2026, 3, 9)), RwSignal::new(None));
    let mut harness = fields(&day, &time);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(named(&mut harness, "Day").expanded, Some(true));
    assert_eq!(active(&mut harness), "Montag 9 März 2026");
    write(&mut harness, "7");
    assert_eq!(text(&mut harness, "Day"), "09.03.2026");
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::Escape);
    assert_eq!(named(&mut harness, "Day").expanded, Some(false));
    assert!(named(&mut harness, "Day").focused);
    assert_eq!(day.get(), date(2026, 3, 9));

    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::Enter);
    assert_eq!(day.get(), date(2026, 3, 16));
    assert_eq!(text(&mut harness, "Day"), "16.03.2026");
    assert!(named(&mut harness, "Day").focused);
    assert!(nodes(&mut harness, Role::Dialog).is_empty());

    let id = named(&mut harness, "Day").id;
    harness.app().set_expanded(id, true);
    harness.settle();
    assert_eq!(nodes(&mut harness, Role::Dialog).len(), 1);
    harness.app().set_expanded(id, false);
    harness.settle();
    assert!(nodes(&mut harness, Role::Dialog).is_empty());
}

#[test]
fn the_button_reads_the_text_before_it_opens_the_calendar() {
    let (day, time) = (RwSignal::new(None), RwSignal::new(None));
    let mut harness = fields(&day, &time);
    write(&mut harness, "2020-02-29");
    let bounds = named(&mut harness, "Day").bounds;
    let button = Point {
        x: bounds.x1 - 10.0,
        y: bounds.y0 + 10.0,
    };
    harness.click(button);
    harness.settle();
    assert_eq!(day.get(), date(2020, 2, 29));
    named(&mut harness, "February 2020");
    harness.click(button);
    harness.settle();
    assert!(nodes(&mut harness, Role::Dialog).is_empty());
}

#[test]
fn a_time_is_typed_or_picked_from_the_list() {
    let (day, time) = (RwSignal::new(None), RwSignal::new(Time::new(14, 40)));
    let mut harness = fields(&day, &time);
    press(&mut harness, Key::Tab);
    assert_eq!(text(&mut harness, "Time"), "2:40 PM");
    press(&mut harness, Key::ArrowDown);
    let focused = |harness: &mut Harness| {
        let options = nodes(harness, Role::ListBoxOption);
        let found = options.into_iter().find(|option| option.focused);
        found.and_then(|option| option.label)
    };
    assert_eq!(focused(&mut harness).as_deref(), Some("2:30 PM"));
    let picked = nodes(&mut harness, Role::ListBoxOption)
        .iter()
        .any(|option| option.selected == Some(true));
    assert!(!picked, "the time lies between two of the list");
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::Enter);
    assert_eq!(time.get(), Time::new(15, 0));
    assert_eq!(text(&mut harness, "Time"), "3:00 PM");

    erase(&mut harness);
    write(&mut harness, "915p");
    press(&mut harness, Key::Enter);
    assert_eq!(time.get(), Time::new(21, 15));
    erase(&mut harness);
    write(&mut harness, "soon");
    press(&mut harness, Key::Tab);
    assert_eq!(time.get(), Time::new(21, 15));
    assert_eq!(text(&mut harness, "Time"), "9:15 PM");
}

#[test]
fn a_finger_picks_a_day_from_a_sheet_in_a_narrow_window() {
    let (day, time) = (RwSignal::new(date(2026, 3, 9)), RwSignal::new(None));
    let mut harness = fields(&day, &time);
    let sheet = Stylesheet::parse("app.css", ":root { --sheet-breakpoint: 500px; }");
    harness.app().add_stylesheet(sheet);
    press(&mut harness, Key::ArrowDown);
    let popup = nodes(&mut harness, Role::Dialog)[0].bounds;
    assert_eq!((popup.x0, popup.x1, popup.y1), (8.0, 322.0, 432.0));
    let cell = named(&mut harness, "Montag 23 März 2026");
    assert!(cell.bounds.width() >= 40.0 && cell.bounds.height() >= 42.0);
    harness.touch_down(1, center(&cell));
    harness.touch_up(1, center(&cell));
    harness.settle();
    assert_eq!(day.get(), date(2026, 3, 23));
    assert!(nodes(&mut harness, Role::Dialog).is_empty());
    harness.app().set_viewport(
        Size {
            width: 600.0,
            height: 440.0,
        },
        1.0,
    );
    harness.settle();
    harness.assert_matches_full_repaint();
}

#[test]
fn the_days_take_the_first_focus_when_the_app_says_so_and_only_once() {
    TextSystem::bundled_only().install();
    let day = RwSignal::new(date(2026, 3, 9));
    let bound = day.clone();
    let mut harness = Harness::new(300.0, 400.0, 1.0, move || {
        panel()
            .column()
            .autofocus_first()
            .child(calendar(bound).autofocus_days())
            .child(button("OK"))
    });
    harness.settle();
    assert_eq!(active(&mut harness), "Monday 9 March 2026");
    press(&mut harness, Key::ArrowRight);
    press(&mut harness, Key::Enter);
    assert_eq!(day.get(), date(2026, 3, 10));

    press(&mut harness, Key::Tab);
    day.set(date(2026, 4, 1));
    harness.settle();
    let nodes = harness.app().semantics_nodes();
    let focused = nodes.into_iter().find(|node| node.focused);
    let focused = focused.and_then(|node| node.label);
    assert_eq!(focused.as_deref(), Some("OK"), "it does not come back");
}

#[test]
fn an_autofocus_around_a_calendar_finds_the_first_button_otherwise() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 400.0, 1.0, || {
        panel()
            .autofocus_first()
            .child(calendar(RwSignal::new(date(2026, 3, 9))))
    });
    harness.settle();
    assert!(named(&mut harness, "Previous month").focused);
}
