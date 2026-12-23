use std::rc::Rc;

use proptest::prelude::*;
use smudge_core::app::App;
use smudge_core::element::{Element, IntoElement, show};
use smudge_core::geometry::{Color, Point};
use smudge_core::input::InputEvent;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::{TextInputExt, TextSystem, text_input};

use super::{ScrollAxis, ScrollExt, ScrollView, scroll};
use crate::{ListScroll, column, row, tabs, virtual_list, virtual_list_keyed_with_scroll};

/// Starts an app from what `ended` keeps, if there is one before it.
fn start<E: IntoElement>(ended: Option<&mut Harness>, build: impl FnOnce() -> E) -> Harness {
    TextSystem::bundled_only().install();
    let record = ended.and_then(|ended| ended.app().save_state(true, |line| panic!("{line}")));
    let restore = |app: &mut App| {
        if let Some(record) = record {
            app.restore_state(&record).expect("a whole record");
        }
    };
    let mut harness = Harness::prepared(100.0, 100.0, 1.0, restore, build);
    harness.settle();
    harness
}

fn wheel(harness: &mut Harness, x: f32, y: f32) {
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x, y },
    });
    harness.settle();
}

/// A cell that is `width` wide, in another color for each `index`.
fn cell(index: usize, width: f32) -> Element<Panel> {
    let shade = (index * 37 % 200) as u8;
    panel()
        .width(px(width))
        .height(px(30.0))
        .shrink(0.0)
        .background(Color::rgb(shade, 255 - shade, 90))
}

/// `count` rows of six cells, 180 wide in all.
fn grid(count: usize) -> Element<Panel> {
    column().children((0..count).map(|line| {
        let cells = (0..6).map(move |index| cell(line * 6 + index, 30.0));
        row().shrink(0.0).children(cells)
    }))
}

fn sized(view: Element<ScrollView>) -> Element<ScrollView> {
    view.width(px(80.0)).height(px(70.0))
}

#[test]
fn a_view_comes_back_where_it_was() {
    let build = || {
        let view = sized(scroll(grid(9)).axis(ScrollAxis::Both));
        view.restore_key("page")
    };
    let top = start(None, build);
    let mut ended = start(None, build);
    wheel(&mut ended, 0.0, 95.0);
    wheel(&mut ended, 35.0, 0.0);
    assert_ne!(ended.pixel(5, 5), top.pixel(5, 5));
    let mut opened = start(Some(&mut ended), build);
    opened.assert_matches(&ended);
    let again = start(Some(&mut opened), build);
    again.assert_matches(&ended);
}

#[test]
fn the_offsets_of_the_app_take_over_what_came_back() {
    for order in [["key", "x", "y"], ["key", "y", "x"], ["x", "y", "key"]] {
        let build = |x: &RwSignal<f32>, y: &RwSignal<f32>| {
            let view = sized(scroll(grid(9)).axis(ScrollAxis::Both));
            order.into_iter().fold(view, |view, part| match part {
                "x" => view.horizontal_offset(x.clone()),
                "y" => view.offset(y.clone()),
                _ => view.restore_key("page"),
            })
        };
        let offsets = || (RwSignal::new(0.0), RwSignal::new(0.0));
        let (x, y) = offsets();
        let mut ended = start(None, || build(&x, &y));
        x.set(35.0);
        y.set(95.0);
        ended.settle();
        let (x, y) = offsets();
        let opened = start(Some(&mut ended), || build(&x, &y));
        assert_eq!((x.get(), y.get()), (35.0, 95.0), "{order:?}");
        opened.assert_matches(&ended);
    }
}

#[test]
fn a_view_that_was_scrolled_up_no_longer_follows_the_end() {
    for key_first in [false, true] {
        for scrolled in [0.0, -40.0] {
            let build = |count, following: &RwSignal<bool>| {
                let view = sized(scroll(grid(count)));
                if key_first {
                    view.restore_key("log").follow_end(following.clone())
                } else {
                    view.follow_end(following.clone()).restore_key("log")
                }
            };
            let mut ended = start(None, || build(9, &RwSignal::new(true)));
            if scrolled != 0.0 {
                wheel(&mut ended, 0.0, scrolled);
            }
            let following = RwSignal::new(true);
            let opened = start(Some(&mut ended), || build(9, &following));
            assert_eq!(following.get(), scrolled == 0.0, "{key_first}");
            opened.assert_matches(&ended);
        }
    }
}

#[test]
fn a_virtual_list_comes_back_at_its_row() {
    let build = || {
        let list = virtual_list(|| 1000, 30.0, |index| cell(index, 80.0));
        sized(list).restore_key("rows")
    };
    let mut ended = start(None, build);
    wheel(&mut ended, 0.0, 9000.0);
    let opened = start(Some(&mut ended), build);
    opened.assert_matches(&ended);
}

#[test]
fn what_a_field_kept_does_not_scroll_a_view() {
    let mut ended = start(None, || {
        text_input(RwSignal::new(String::from("text"))).restore_key("page")
    });
    let build = || sized(scroll(grid(9))).restore_key("page");
    start(Some(&mut ended), build).assert_matches(&start(None, build));
}

/// A view whose grid is there once `loaded` is set.
fn late(loaded: &RwSignal<bool>, offset: &RwSignal<f32>) -> Element<ScrollView> {
    let loaded = loaded.clone();
    let grid = show(move || loaded.get(), || grid(9));
    let view = sized(scroll(column().child(grid)));
    view.offset(offset.clone()).restore_key("page")
}

#[test]
fn a_view_holds_its_place_until_its_content_is_there() {
    let there = RwSignal::new(true);
    let mut ended = start(None, || late(&there, &RwSignal::new(0.0)));
    wheel(&mut ended, 0.0, 95.0);
    let top = start(None, || late(&there, &RwSignal::new(0.0)));
    assert_ne!(ended.pixel(5, 5), top.pixel(5, 5));
    for ends in 0..3 {
        let start_late = |from: &mut Harness| {
            let (loaded, offset) = (RwSignal::new(false), RwSignal::new(0.0));
            let opened = start(Some(from), || late(&loaded, &offset));
            (opened, loaded, offset)
        };
        let mut now = start_late(&mut ended);
        for _ in 0..ends {
            now = start_late(&mut now.0);
        }
        let (mut opened, loaded, offset) = now;
        loaded.set(true);
        opened.settle();
        assert_eq!(offset.get(), 95.0, "{ends}");
        opened.assert_matches(&ended);
    }
}

#[test]
fn whoever_scrolls_first_ends_the_waiting() {
    let there = RwSignal::new(true);
    let mut ended = start(None, || late(&there, &RwSignal::new(0.0)));
    wheel(&mut ended, 0.0, 95.0);
    let (loaded, offset) = (RwSignal::new(false), RwSignal::new(0.0));
    let mut opened = start(Some(&mut ended), || late(&loaded, &offset));
    offset.set(0.0);
    opened.settle();
    loaded.set(true);
    opened.settle();
    assert_eq!(offset.get(), 0.0);
    offset.set(30.0);
    opened.settle();
    assert_eq!(offset.get(), 30.0);
}

#[test]
fn a_place_on_a_page_that_is_not_open_is_kept() {
    let build = |page: &RwSignal<usize>, offset: &RwSignal<f32>| {
        let offset = offset.clone();
        let view = move || sized(scroll(grid(9))).offset(offset).restore_key("page");
        tabs(page.clone()).tab("A", view).tab("B", panel)
    };
    let (page, offset) = (RwSignal::new(0), RwSignal::new(0.0));
    let mut ended = start(None, || build(&page, &offset));
    offset.set(95.0);
    ended.settle();
    page.set(1);
    ended.settle();
    for _ in 0..3 {
        let (page, offset) = (RwSignal::new(1), RwSignal::new(0.0));
        ended = start(Some(&mut ended), || build(&page, &offset));
        assert_eq!(offset.get(), 95.0);
    }
}

#[test]
fn a_value_that_came_back_is_given_once() {
    let build = || sized(scroll(grid(9))).restore_key("page");
    let mut ended = start(None, build);
    wheel(&mut ended, 0.0, 95.0);
    let offset = RwSignal::new(0.0);
    let opened = start(Some(&mut ended), || {
        let view = build().offset(offset.clone());
        offset.set(30.0);
        view.horizontal_offset(RwSignal::new(0.0))
            .follow_end(RwSignal::new(false))
    });
    assert_eq!(offset.get(), 30.0);
    let place = RwSignal::new(30.0);
    opened.assert_matches(&start(None, || build().offset(place)));
}

#[test]
fn a_view_at_its_end_is_kept_where_it_shows() {
    let mut ended = start(None, || {
        let view = sized(scroll(grid(9)).follow_end(RwSignal::new(true)));
        view.restore_key("log")
    });
    let build = || sized(scroll(grid(9))).restore_key("log");
    start(Some(&mut ended), build).assert_matches(&ended);
}

#[test]
fn a_view_that_the_core_holds_at_its_end_is_kept_where_it_shows() {
    let mut ended = start(None, || {
        let view = sized(scroll(grid(9))).follow(RwSignal::new(true));
        view.restore_key("log")
    });
    let build = || sized(scroll(grid(9))).restore_key("log");
    let top = start(None, build);
    assert_ne!(ended.pixel(5, 5), top.pixel(5, 5));
    start(Some(&mut ended), build).assert_matches(&ended);
}

#[test]
fn a_view_holds_its_place_while_its_content_grows() {
    let build = |parts: &[RwSignal<bool>; 3], offset: &RwSignal<f32>| {
        let parts = parts
            .clone()
            .map(|part| show(move || part.get(), || grid(3).shrink(0.0)));
        let view = sized(scroll(column().children(parts)));
        view.offset(offset.clone()).restore_key("page")
    };
    let parts = |there| [(); 3].map(|()| RwSignal::new(there));
    let mut ended = start(None, || build(&parts(true), &RwSignal::new(0.0)));
    wheel(&mut ended, 0.0, 150.0);
    let (parts, offset) = (parts(false), RwSignal::new(0.0));
    let mut opened = start(Some(&mut ended), || build(&parts, &offset));
    for (part, wanted) in parts.iter().zip([0.0, 80.0, 150.0]) {
        part.set(true);
        opened.settle();
        assert_eq!(offset.get(), wanted);
    }
    for (there, wanted) in [(false, 80.0), (true, 80.0)] {
        parts[2].set(there);
        opened.settle();
        assert_eq!(offset.get(), wanted, "it was there and holds nothing more");
    }
}

#[test]
fn a_view_that_followed_its_end_holds_no_place() {
    let there = RwSignal::new(true);
    let build = |loaded: &RwSignal<bool>, following: &RwSignal<bool>, offset: &RwSignal<f32>| {
        late(loaded, offset).follow_end(following.clone())
    };
    let (following, offset) = (RwSignal::new(true), RwSignal::new(0.0));
    let mut ended = start(None, || build(&there, &following, &offset));
    assert_eq!(offset.get(), 170.0);
    let (loaded, offset) = (RwSignal::new(false), RwSignal::new(0.0));
    let following = RwSignal::new(true);
    let mut opened = start(Some(&mut ended), || build(&loaded, &following, &offset));
    following.set(false);
    opened.settle();
    loaded.set(true);
    opened.settle();
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn a_second_key_takes_the_place_of_the_first() {
    let part = |key: &str, x: f32, y: f32, following: bool| {
        let (x, y, following) = (RwSignal::new(x), RwSignal::new(y), RwSignal::new(following));
        let view = sized(scroll(grid(9)).axis(ScrollAxis::Both));
        let view = view.offset(y.clone()).horizontal_offset(x.clone());
        let view = view.follow_end(following.clone()).restore_key(key);
        (view, x, y, following)
    };
    let mut ended = start(None, || {
        column()
            .child(part("one", 20.0, 95.0, false).0)
            .child(part("two", 35.0, 60.0, false).0)
    });
    for (key, wanted) in [("two", (35.0, 60.0, false)), ("none", (5.0, 10.0, true))] {
        let mut signals = None;
        let mut opened = start(Some(&mut ended), || {
            let (view, x, y, following) = part("one", 5.0, 10.0, true);
            assert_eq!((x.get(), y.get(), following.get()), (20.0, 95.0, false));
            let view = view.restore_key(key);
            signals = Some((x.get(), y.get(), following.get()));
            view
        });
        assert_eq!(signals, Some(wanted));
        let record = opened.app().save_state(true, |line| panic!("{line}"));
        assert!(record.is_some());
    }
}

#[test]
fn a_view_is_told_once_that_it_no_longer_follows_its_end() {
    let view = |following: &RwSignal<bool>| {
        let view = sized(scroll(grid(9))).restore_key("log");
        view.follow_end(following.clone())
    };
    let mut ended = start(None, || view(&RwSignal::new(false)));
    let [first, second] = [RwSignal::new(true), RwSignal::new(true)];
    start(Some(&mut ended), || view(&first).follow_end(second.clone()));
    assert_eq!((first.get(), second.get()), (false, true));
}

/// A list with a row for each key, which are 20 to 140 high.
fn keyed(items: &RwSignal<Rc<[usize]>>, at: &ListScroll) -> Element<ScrollView> {
    let items = items.clone();
    let row = |key: &usize| cell(*key, 80.0).height(px(20.0 + (*key % 5) as f32 * 30.0));
    let list = virtual_list_keyed_with_scroll(move || items.get(), |key| *key, 24.0, row, None, at);
    sized(list).restore_key("rows")
}

fn keys(keys: impl IntoIterator<Item = usize>) -> RwSignal<Rc<[usize]>> {
    RwSignal::new(keys.into_iter().collect())
}

/// Scrolls through a keyed list, so that it has measured every row above.
fn read_far() -> Harness {
    let mut ended = start(None, || keyed(&keys(0..500), &ListScroll::new()));
    let top = rows_of(&ended);
    for _ in 0..100 {
        wheel(&mut ended, 0.0, 57.0);
    }
    assert_ne!(rows_of(&ended), top);
    assert_ne!(ended.pixel(5, 35), Some([255; 4]), "there are rows");
    ended
}

/// The colors of the rows from top to bottom. The bar beside them has another
/// length for as long as rows are not measured.
fn rows_of(harness: &Harness) -> Vec<Option<[u8; 4]>> {
    (0..70).map(|y| harness.pixel(5, y)).collect()
}

#[test]
fn a_keyed_list_comes_back_at_the_row_with_the_key() {
    let mut ended = read_far();
    let all = || keys(0..500);
    for (at, items) in [all(), keys((1000..1040).chain(0..500)), keys(3..500)]
        .into_iter()
        .enumerate()
    {
        let mut opened = start(Some(&mut ended), || keyed(&items, &ListScroll::new()));
        assert_eq!(rows_of(&opened), rows_of(&ended), "{at}");
        let again = start(Some(&mut opened), || keyed(&all(), &ListScroll::new()));
        assert_eq!(rows_of(&again), rows_of(&ended), "{at}");
    }
}

#[test]
fn a_keyed_list_without_the_row_shows_the_one_in_its_place() {
    let mut ended = read_far();
    let other = keys((0..500).map(|key| key + 1000));
    let opened = start(Some(&mut ended), || keyed(&other, &ListScroll::new()));
    let at = ListScroll::new();
    let mut wanted = start(None, || keyed(&other, &at));
    for _ in 0..100 {
        wheel(&mut wanted, 0.0, 57.0);
    }
    assert_eq!(rows_of(&opened), rows_of(&wanted));
}

#[test]
fn a_keyed_list_waits_for_its_rows() {
    let mut ended = read_far();
    let all: Vec<_> = (0..500).collect();
    let longer: Vec<_> = (1000..1040).chain(0..500).collect();
    let mut sees = |first: &[usize], then: &[usize]| {
        let items = keys(first.iter().copied());
        let mut waits = start(Some(&mut ended), || keyed(&items, &ListScroll::new()));
        let mut opened = start(Some(&mut waits), || keyed(&items, &ListScroll::new()));
        items.set(then.into());
        opened.settle();
        assert_eq!(rows_of(&opened), rows_of(&ended), "{}", first.len());
    };
    sees(&[], &all);
    sees(&[], &longer);
    sees(&all[..20], &longer);
    for first in 60..90 {
        sees(&all[..first], &all);
    }
}

#[test]
fn whoever_scrolls_a_keyed_list_first_ends_its_waiting() {
    let mut ended = read_far();
    let revealed = RwSignal::new(None);
    let at = ListScroll::new();
    let mut scrolls = |by: &dyn Fn(&mut Harness), wanted: f32| {
        let items = keys(0..20);
        let mut opened = start(Some(&mut ended), || {
            let items = items.clone();
            let row = |key: &usize| cell(*key, 80.0);
            let reveal = Some(revealed.clone());
            let all = move || items.get();
            let list = virtual_list_keyed_with_scroll(all, |key| *key, 30.0, row, reveal, &at);
            sized(list).restore_key("rows")
        });
        by(&mut opened);
        opened.settle();
        assert_eq!(at.offset(), wanted);
        items.set((0..500).collect());
        opened.settle();
        assert_eq!(at.offset(), wanted);
    };
    let end = 20.0 * 30.0 - 100.0;
    scrolls(&|opened| wheel(opened, 0.0, -30.0), end - 30.0);
    scrolls(&|_| at.seek(45.0), 45.0);
    scrolls(&|_| at.seek(end), end);
    scrolls(&|_| revealed.set(Some(2)), 60.0);
    scrolls(&|_| revealed.set(Some(19)), end);
}

#[test]
fn a_second_key_of_a_list_takes_the_place_of_the_first() {
    let mut ended = read_far();
    let all = keys(0..500);
    let build = || keyed(&all, &ListScroll::new()).restore_key("none");
    let opened = start(Some(&mut ended), build);
    assert_eq!(rows_of(&opened), rows_of(&start(None, build)));
}

#[test]
fn a_list_that_came_back_scrolls_on() {
    let mut ended = read_far();
    let at = ListScroll::new();
    let mut opened = start(Some(&mut ended), || keyed(&keys(0..500), &at));
    for _ in 0..3 {
        wheel(&mut opened, 0.0, 57.0);
        wheel(&mut ended, 0.0, 57.0);
        assert_eq!(rows_of(&opened), rows_of(&ended));
    }
    at.seek(0.0);
    opened.settle();
    assert_eq!(at.offset(), 0.0);
}

#[test]
fn a_list_of_lines_comes_back_at_its_row_with_other_heights() {
    let build = |height: f32| {
        let row = move |index| cell(index, 80.0).height(px(height));
        sized(virtual_list(|| 1000, height, row)).restore_key("rows")
    };
    let mut ended = start(None, || build(30.0));
    wheel(&mut ended, 0.0, 9015.0);
    let opened = start(Some(&mut ended), || build(60.0));
    let mut wanted = start(None, || build(60.0));
    wheel(&mut wanted, 0.0, 300.0 * 60.0 + 30.0);
    opened.assert_matches(&wanted);
}

proptest! {
    #[test]
    fn what_no_view_writes_is_refused(mut state in prop::collection::vec(any::<u8>(), 0..45)) {
        if let Some(first) = state.first_mut() {
            *first %= 4;
        }
        let place = super::restored::read(&state);
        let is_whole = matches!(state.len(), 9 | 34) && state[0] < 3;
        let numbers: &[usize] = if state.len() == 34 { &[1, 5, 26, 30] } else { &[1, 5] };
        let is_finite = |at: &usize| {
            f32::from_le_bytes(state[*at..at + 4].try_into().expect("four bytes")).is_finite()
        };
        let is_flag = state.len() != 34 || state[17] < 2;
        prop_assert_eq!(place.is_some(), is_whole && is_flag && numbers.iter().all(is_finite));
    }
}
