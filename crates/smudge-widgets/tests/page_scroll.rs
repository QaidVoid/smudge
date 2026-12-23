//! How a screen reader scrolls a view: a page at a time, without a pointer.

use std::collections::BTreeSet;
use std::rc::Rc;

use smudge_core::element::IntoElement;
use smudge_core::geometry::Rect;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, ScrollDirection, ScrollRoom, SemanticsNode};
use smudge_core::style::{Overflow, WritingDirection, px};
use smudge_core::tree::WidgetId;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{
    ScrollAxis, ScrollExt, column, scroll, slider, virtual_list, virtual_list_keyed,
};

/// The size of the window, which the views of these tests fill.
const WINDOW: (f32, f32) = (200.0, 100.0);

/// The height of one row. Five fill the window.
const ROW: f32 = 20.0;

fn harness<E: IntoElement>(build: impl FnOnce() -> E) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, build);
    harness.settle();
    harness
}

fn nodes(harness: &mut Harness, role: Role) -> Vec<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().filter(|node| node.role == role).collect()
}

fn view(harness: &mut Harness) -> WidgetId {
    nodes(harness, Role::ScrollView)[0].id
}

fn room(harness: &mut Harness, id: WidgetId) -> ScrollRoom {
    let node = harness.app().semantics_node(id).expect("the view projects");
    node.scroll.expect("the view scrolls")
}

/// Scrolls `id` and returns whether it moved, after the frames that follow.
fn go(harness: &mut Harness, id: WidgetId, direction: ScrollDirection) -> bool {
    let moved = harness.app().scroll(id, direction);
    harness.settle();
    moved
}

/// The places of the rows in sight, and of those that show whole.
fn shown(harness: &mut Harness) -> (Vec<usize>, Vec<usize>) {
    let place = |row: &SemanticsNode| row.position.expect("a row has a place");
    let mut rows = nodes(harness, Role::ListItem);
    rows.retain(|row| row.bounds.y1 > 0.5 && row.bounds.y0 < WINDOW.1 - 0.5);
    let whole = |row: &&SemanticsNode| row.bounds.y0 >= -0.5 && row.bounds.y1 <= WINDOW.1 + 0.5;
    (
        rows.iter().map(place).collect(),
        rows.iter().filter(whole).map(place).collect(),
    )
}

/// Goes from one end of a list to the other, and checks that the last row in
/// sight shows whole on the next page and that no row is passed over.
fn read_through(harness: &mut Harness, direction: ScrollDirection, count: usize) {
    let id = view(harness);
    let mut page = shown(harness);
    let mut seen: BTreeSet<usize> = page.1.iter().copied().collect();
    while go(harness, id, direction) {
        let next = shown(harness);
        let last = match direction {
            ScrollDirection::Down => page.0.iter().max(),
            _ => page.0.iter().min(),
        };
        let last = last.expect("a page shows rows");
        assert!(next.1.contains(last), "{next:?} holds row {last}");
        assert_ne!(next, page, "a scroll that moved shows other rows");
        seen.extend(&next.1);
        page = next;
    }
    assert_eq!(seen, (0..count).collect());
}

#[test]
fn a_list_that_builds_its_rows_is_read_from_end_to_end() {
    let mut harness = harness(|| {
        virtual_list(|| 63, ROW, |index| label(format!("Row {index}"))).height(px(WINDOW.1))
    });
    read_through(&mut harness, ScrollDirection::Down, 63);
    read_through(&mut harness, ScrollDirection::Up, 63);
}

#[test]
fn a_keyed_list_that_measures_its_rows_is_read_from_end_to_end() {
    let mut harness = harness(|| {
        let items: Rc<[usize]> = (0..63).collect();
        virtual_list_keyed(
            move || Rc::clone(&items),
            |item| *item,
            ROW,
            |item| panel().height(px(ROW + (item % 3) as f32 * 7.0)),
        )
        .height(px(WINDOW.1))
    });
    read_through(&mut harness, ScrollDirection::Down, 63);
    read_through(&mut harness, ScrollDirection::Up, 63);
}

#[test]
fn a_page_of_plain_text_keeps_a_line() {
    let mut harness = harness(|| {
        scroll(column().child(panel().height(px(1000.0)).shrink(0.0))).height(px(WINDOW.1))
    });
    let id = view(&mut harness);
    assert!(go(&mut harness, id, ScrollDirection::Down));
    let up = room(&mut harness, id).up;
    assert!(up > WINDOW.1 * 0.5 && up < WINDOW.1, "scrolled by {up}");
}

#[test]
fn a_row_taller_than_the_view_still_scrolls_by_half_of_it() {
    let mut harness = harness(|| {
        let rows = (0..3).map(|_| panel().height(px(400.0)).shrink(0.0).role(Role::ListItem));
        scroll(rows.fold(column(), |column, row| column.child(row))).height(px(WINDOW.1))
    });
    let id = view(&mut harness);
    assert!(go(&mut harness, id, ScrollDirection::Down));
    assert_eq!(room(&mut harness, id).up, WINDOW.1 * 0.5);
}

#[test]
fn a_page_of_rows_that_nearly_fill_the_view_keeps_the_last_one() {
    for heights in [[70.0, 70.0], [30.0, 90.0], [10.0, 95.0]] {
        let mut harness = harness(move || {
            let rows = (0..9).map(|row| {
                panel()
                    .height(px(heights[row % 2]))
                    .shrink(0.0)
                    .role(Role::ListItem)
                    .accessible_position(row)
            });
            scroll(rows.fold(column(), |column, row| column.child(row))).height(px(WINDOW.1))
        });
        read_through(&mut harness, ScrollDirection::Down, 9);
        read_through(&mut harness, ScrollDirection::Up, 9);
    }
}

#[test]
fn a_page_is_what_shows_of_a_view_that_something_cuts_off() {
    let mut harness = harness(|| {
        let rows = (0..40).map(|row| {
            panel()
                .height(px(ROW))
                .shrink(0.0)
                .role(Role::ListItem)
                .accessible_position(row)
        });
        let view = scroll(rows.fold(column(), |column, row| column.child(row)));
        column()
            .height(px(WINDOW.1))
            .overflow(Overflow::Clip)
            .child(view.height(px(300.0)).shrink(0.0))
    });
    let id = view(&mut harness);
    assert!(go(&mut harness, id, ScrollDirection::Down));
    assert_eq!(room(&mut harness, id).up, WINDOW.1 - ROW);
}

#[test]
fn a_view_at_its_end_does_not_move_the_one_around_it() {
    let mut harness = harness(|| {
        let inner = scroll(column().child(panel().height(px(80.0)).shrink(0.0))).height(px(60.0));
        let content = column()
            .child(inner)
            .child(panel().height(px(600.0)).shrink(0.0));
        scroll(content).height(px(WINDOW.1))
    });
    let views = nodes(&mut harness, Role::ScrollView);
    let (outer, inner) = (views[0].id, views[1].id);
    assert!(go(&mut harness, inner, ScrollDirection::Down));
    assert!(!go(&mut harness, inner, ScrollDirection::Down));
    assert!(!go(&mut harness, inner, ScrollDirection::Right));
    assert_eq!(room(&mut harness, outer).up, 0.0);
    assert!(go(&mut harness, outer, ScrollDirection::Down));
}

#[test]
fn a_sideways_view_goes_the_way_its_content_lies() {
    for (direction, open, shut) in [
        (
            WritingDirection::LeftToRight,
            ScrollDirection::Right,
            ScrollDirection::Left,
        ),
        (
            WritingDirection::RightToLeft,
            ScrollDirection::Left,
            ScrollDirection::Right,
        ),
    ] {
        let mut harness = harness(move || {
            scroll(panel().width(px(900.0)).height(px(20.0)).shrink(0.0))
                .axis(ScrollAxis::Horizontal)
                .writing_direction(direction)
        });
        let id = view(&mut harness);
        assert!(!go(&mut harness, id, shut), "{direction:?} starts there");
        let before = room(&mut harness, id);
        assert!(go(&mut harness, id, open), "{direction:?}");
        let after = room(&mut harness, id);
        assert!(after.toward(open) < before.toward(open));
        assert!(after.toward(shut) > 0.0);
        assert!(go(&mut harness, id, shut));
    }
}

#[test]
fn a_disabled_view_and_a_slider_are_not_scrolled() {
    let value = RwSignal::new(0.5);
    let shown = value.clone();
    let mut harness = harness(move || {
        column().child(slider(shown, 0.0..=1.0, 0.1)).child(
            scroll(panel().height(px(900.0)).shrink(0.0))
                .height(px(50.0))
                .disabled(true),
        )
    });
    let slider = nodes(&mut harness, Role::Slider)[0].id;
    let id = view(&mut harness);
    for direction in [ScrollDirection::Up, ScrollDirection::Down] {
        assert!(!go(&mut harness, slider, direction));
        assert!(!go(&mut harness, id, direction));
    }
    assert_eq!(value.get(), 0.5);
    assert_eq!(nodes(&mut harness, Role::Slider)[0].scroll, None);
}

#[test]
fn the_room_follows_content_that_grows_in_place() {
    let height = RwSignal::new(150.0);
    let read = height.clone();
    let mut harness = harness(move || {
        scroll(
            panel()
                .height(move || px(read.get()))
                .shrink(0.0)
                .role(Role::Group),
        )
        .height(px(WINDOW.1))
    });
    let id = view(&mut harness);
    harness.app().take_a11y_changes();
    assert_eq!(room(&mut harness, id).down, 50.0);
    height.set(400.0);
    harness.settle();
    assert_eq!(room(&mut harness, id).down, 300.0);
    assert!(harness.app().take_a11y_changes().changed.contains(&id));
    let content = nodes(&mut harness, Role::Group)[0].bounds;
    assert_eq!(content, Rect::new(0.0, 0.0, WINDOW.0, 400.0));
}
